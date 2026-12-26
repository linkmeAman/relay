import 'dart:typed_data';

import '../../../bridge/generated/api/taste.dart' as bridge_taste;
import '../../../core/errors/relay_failure.dart';
import '../../../services/engine/account_engine.dart';
import '../domain/taste_models.dart';
import 'taste_bridge_api.dart';
import 'taste_repository.dart';

/// Bridge-backed [TasteRepository] (UIA-015, UIA-018, ADR-066).
///
/// The Memes service sits on the chat's encrypted store, so every call goes
/// through the account's [AccountEngine], which the chats provide: it configures
/// the engine, repeats a call after a restart, maps errors, and drops what arrives
/// after the account has ended.
class BridgeTasteRepository implements TasteRepository {
  const BridgeTasteRepository(
    this._engine, {
    this._api = const FrbTasteBridgeApi(),
  });

  /// The consent text the join screen shows (ADR-064).
  static const String consentVersion = '1';

  final AccountEngine _engine;
  final TasteBridgeApi _api;

  Future<T> _run<T>(Future<T> Function() call) => _engine.runForAccount(call);

  @override
  Future<TasteAccess> access() async => _access(await _run(_api.access));

  @override
  Future<TasteAccess> join({
    required String? after,
    required bool adult,
    required bool introductions,
    required TasteProfile? profile,
  }) async => _access(
    await _run(
      () => _api.join(
        after: after,
        adult: adult,
        consentVersion: consentVersion,
        introductions: introductions,
        profile: adult && profile != null ? _profileRow(profile) : null,
      ),
    ),
  );

  @override
  Future<TasteMembership> updateProfile(
    TasteMembership membership,
    TasteProfile profile,
  ) async => _membership(
    await _run(
      () => _api.updateProfile(
        membershipId: membership.id,
        generation: membership.generation,
        profile: _profileRow(profile),
      ),
    ),
  );

  @override
  Future<TasteMembership> setPaused(
    TasteMembership membership,
    bool paused,
  ) async => _membership(
    await _run(
      () => _api.setPaused(
        membershipId: membership.id,
        generation: membership.generation,
        paused: paused,
      ),
    ),
  );

  @override
  Future<TasteMembership> setIntroductions(
    TasteMembership membership,
    bool introductions,
  ) async => _membership(
    await _run(
      () => _api.setIntroductions(
        membershipId: membership.id,
        generation: membership.generation,
        introductions: introductions,
      ),
    ),
  );

  @override
  Future<void> leave(String membershipId) =>
      _run(() => _api.leave(membershipId));

  @override
  Future<List<TasteCard>> deck(String membershipId) async {
    final rows = await _run(() => _api.deck(membershipId));
    return [for (final row in rows) _card(row)];
  }

  @override
  Future<Uint8List> picture(String hash) async =>
      Uint8List.fromList(await _run(() => _api.picture(hash)));

  @override
  Future<List<TasteCardAnswer>> answers(String membershipId) async {
    final rows = await _run(() => _api.answers(membershipId));
    return [for (final row in rows) _answer(row)];
  }

  @override
  Future<void> answer(String membershipId, TasteCardAnswer answer) => _run(
    () => _api.answer(
      membershipId,
      bridge_taste.TasteAnswerRow(
        cardId: answer.cardId,
        answer: answer.answer.name,
        tone: switch (answer.tone) {
          null => null,
          TasteTone.soMe => 'so_me',
          TasteTone.darkButFunny => 'dark_but_funny',
          TasteTone.sendingToFriend => 'sending_to_friend',
        },
      ),
    ),
  );

  @override
  Stream<bool> watchUnsent() => _engine.watchForAccount(_api.unsent);

  @override
  Future<void> flush() => _run(_api.flush);

  @override
  Future<TasteIntroductionState> introduction() async {
    final answer = await _run(_api.introduction);
    final found = answer.introduction;
    return (
      introduction: found == null ? null : _introduction(found),
      reason: switch (answer.reason) {
        null => null,
        'switched_off' => NoIntroduction.switchedOff,
        'not_enough_answers' => NoIntroduction.notEnoughAnswers,
        'waiting' => NoIntroduction.waiting,
        _ => NoIntroduction.unknown,
      },
    );
  }

  @override
  Future<String?> reply(String introductionId, IntroductionReply reply) => _run(
    () => _api.reply(introductionId, switch (reply) {
      IntroductionReply.interested => 'interested',
      IntroductionReply.notNow => 'not_now',
    }),
  );

  // Every reason's wire name is its Dart name.
  @override
  Future<void> report(String introductionId, TasteReportReason reason) =>
      _run(() => _api.report(introductionId, reason.name));

  static TasteAccess _access(bridge_taste.TasteAccessRow row) {
    if (!row.available) {
      return TasteUnavailable(
        leaveId: row.leaveId,
        introductionId: row.introductionId,
      );
    }
    if (row.membership case final membership?) {
      return TasteMember(
        membership: _membership(membership),
        answered: row.answered,
        introductionId: row.introductionId,
      );
    }
    return row.refused
        ? const TasteRefused()
        : TasteNewcomer(newest: row.newest);
  }

  static bridge_taste.TasteProfileRow _profileRow(TasteProfile profile) =>
      bridge_taste.TasteProfileRow(
        nickname: profile.nickname,
        city: profile.city,
        language: profile.language,
        intent: switch (profile.intent) {
          TasteIntent.casualTalk => 'casual_talk',
          TasteIntent.friendship => 'friendship',
          TasteIntent.open => 'open',
        },
        // Every tag's wire name is its Dart name.
        humourTags: [for (final tag in profile.humourTags) tag.name],
      );

  static TasteMembership _membership(bridge_taste.TasteMembershipRow row) =>
      TasteMembership(
        id: row.id,
        profile: TasteProfile(
          nickname: row.profile.nickname,
          city: row.profile.city,
          language: row.profile.language,
          intent: switch (row.profile.intent) {
            'casual_talk' => TasteIntent.casualTalk,
            'friendship' => TasteIntent.friendship,
            _ => TasteIntent.open,
          },
          humourTags: [
            for (final wire in row.profile.humourTags)
              ?HumourTag.values.asNameMap()[wire],
          ],
        ),
        introductions: row.introductions,
        paused: row.paused,
        generation: row.generation,
      );

  static TasteCard _card(bridge_taste.TasteCardRow row) => TasteCard(
    id: row.id,
    position: row.position,
    description: row.description,
    picture: row.picture,
  );

  /// An answer this version does not know counts as none.
  static TasteCardAnswer _answer(bridge_taste.TasteAnswerRow row) {
    final answer = TasteAnswer.values.asNameMap()[row.answer];
    return TasteCardAnswer(
      cardId: row.cardId,
      answer: answer ?? TasteAnswer.none,
      tone: answer != TasteAnswer.like
          ? null
          : switch (row.tone) {
              'so_me' => TasteTone.soMe,
              'dark_but_funny' => TasteTone.darkButFunny,
              'sending_to_friend' => TasteTone.sendingToFriend,
              _ => null,
            },
    );
  }

  static TasteIntroduction _introduction(
    bridge_taste.TasteIntroductionRow row,
  ) {
    final closesAt = DateTime.tryParse(row.closesAt);
    if (closesAt == null) {
      throw const RelayFailure(RelayErrorCode.internal);
    }
    return TasteIntroduction(
      id: row.id,
      nickname: row.nickname,
      shared: [for (final card in row.shared) _card(card)],
      closesAt: closesAt.toLocal(),
      reply: switch (row.reply) {
        'interested' => IntroductionReply.interested,
        'not_now' => IntroductionReply.notNow,
        _ => null,
      },
      conversationId: row.conversationId,
    );
  }
}
