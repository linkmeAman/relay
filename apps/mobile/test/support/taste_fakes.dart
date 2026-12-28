import 'dart:async';
import 'dart:convert';
import 'dart:typed_data';

import 'package:flutter_riverpod/misc.dart';
import 'package:relay/features/taste/application/taste_unsaved.dart';
import 'package:relay/features/taste/data/taste_repository.dart';
import 'package:relay/features/taste/domain/taste_models.dart';

const tasteProfile = TasteProfile(
  nickname: 'Kiwi',
  city: 'Pune',
  language: 'en',
  intent: TasteIntent.open,
  humourTags: [HumourTag.dry],
);

TasteMembership tasteMembership({
  String id = 'm-1',
  TasteProfile profile = tasteProfile,
  bool introductions = true,
  bool paused = false,
  int generation = 0,
}) => TasteMembership(
  id: id,
  profile: profile,
  introductions: introductions,
  paused: paused,
  generation: generation,
);

TasteMember tasteMember({
  String id = 'm-1',
  TasteProfile profile = tasteProfile,
  bool introductions = true,
  bool paused = false,
  int answered = 0,
  String? introductionId,
}) => TasteMember(
  introductionId: introductionId,
  membership: tasteMembership(
    id: id,
    profile: profile,
    introductions: introductions,
    paused: paused,
  ),
  answered: answered,
);

List<TasteCard> tasteCards(int count) => [
  for (var i = 1; i <= count; i += 1)
    TasteCard(
      id: 'card-$i',
      position: i,
      description: 'Meme $i',
      picture: 'hash-$i',
    ),
];

TasteIntroduction tasteIntroduction({
  String id = 'i-1',
  IntroductionReply? reply,
  String? conversationId,
}) => TasteIntroduction(
  id: id,
  nickname: 'Mango',
  shared: tasteCards(3),
  closesAt: DateTime(2027, 1, 4, 18),
  reply: reply,
  conversationId: conversationId,
);

/// One transparent pixel.
final Uint8List tastePixel = base64Decode(
  'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA'
  '60e6kgAAAABJRU5ErkJggg==',
);

/// The Memes area of one account as a server and this phone would answer.
class FakeTasteRepository implements TasteRepository {
  FakeTasteRepository(this.current, {int cards = 5})
    : cards = tasteCards(cards);

  /// What [access] answers; joining and changes move it on.
  TasteAccess current;

  /// What [join] answers instead of a new membership.
  TasteAccess? joinAnswer;
  List<TasteCard> cards;
  final Map<String, TasteCardAnswer> kept = {};
  TasteIntroductionState introductionState = (
    introduction: tasteIntroduction(),
    reason: null,
  );

  /// The chat that a reply opens.
  String? chat;

  /// Every call in order, such as `answer card-1 like soMe`.
  final List<String> calls = [];

  /// What the calls with this first word wait for, and what they throw.
  final Map<String, Completer<void>> gates = {};
  final Map<String, Object> failures = {};

  /// The arguments of the last join and profile change.
  ({String? after, bool adult, bool introductions, TasteProfile? profile})?
  joined;
  TasteProfile? saved;

  final StreamController<bool> unsent = StreamController.broadcast();

  Iterable<String> called(String name) =>
      calls.where((call) => call.split(' ').first == name);

  Future<T> _answer<T>(String call, T Function() answer) async {
    final name = call.split(' ').first;
    calls.add(call);
    await gates[name]?.future;
    if (failures[name] case final failure?) throw failure;
    return answer();
  }

  @override
  Future<TasteAccess> access() => _answer('access', () => current);

  @override
  Future<TasteAccess> join({
    required String? after,
    required bool adult,
    required bool introductions,
    required TasteProfile? profile,
  }) {
    joined = (
      after: after,
      adult: adult,
      introductions: introductions,
      profile: profile,
    );
    return _answer('join', () {
      return current =
          joinAnswer ??
          (adult
              ? tasteMember(profile: profile!, introductions: introductions)
              : const TasteRefused());
    });
  }

  Future<TasteMembership> _change(
    String call,
    TasteMembership old, {
    TasteProfile? profile,
    bool? paused,
    bool? introductions,
  }) => _answer(call, () {
    final next = TasteMembership(
      id: old.id,
      profile: profile ?? old.profile,
      introductions: introductions ?? old.introductions,
      paused: paused ?? old.paused,
      generation: old.generation + 1,
    );
    current = TasteMember(membership: next, answered: 0);
    return next;
  });

  @override
  Future<TasteMembership> updateProfile(
    TasteMembership membership,
    TasteProfile profile,
  ) {
    saved = profile;
    return _change(
      'updateProfile ${membership.id} ${membership.generation}',
      membership,
      profile: profile,
    );
  }

  @override
  Future<TasteMembership> setPaused(TasteMembership membership, bool paused) =>
      _change('setPaused $paused', membership, paused: paused);

  @override
  Future<TasteMembership> setIntroductions(
    TasteMembership membership,
    bool introductions,
  ) => _change(
    'setIntroductions $introductions',
    membership,
    introductions: introductions,
  );

  @override
  Future<void> leave(String membershipId) => _answer('leave $membershipId', () {
    kept.clear();
    current = current is TasteUnavailable
        ? const TasteUnavailable()
        : TasteNewcomer(newest: membershipId);
  });

  @override
  Future<List<TasteCard>> deck(String membershipId) =>
      _answer('deck $membershipId', () => cards);

  @override
  Future<Uint8List> picture(String hash) =>
      _answer('picture $hash', () => tastePixel);

  @override
  Future<List<TasteCardAnswer>> answers(String membershipId) =>
      _answer('answers $membershipId', () => kept.values.toList());

  @override
  Future<void> answer(String membershipId, TasteCardAnswer answer) => _answer(
    ['answer', answer.cardId, answer.answer.name, ?answer.tone?.name].join(' '),
    () => kept[answer.cardId] = answer,
  );

  @override
  Stream<bool> watchUnsent() => unsent.stream;

  @override
  Future<void> flush() => _answer('flush', () {});

  @override
  Future<TasteIntroductionState> introduction() =>
      _answer('introduction', () => introductionState);

  @override
  Future<String?> reply(String introductionId, IntroductionReply reply) =>
      _answer('reply $introductionId ${reply.name}', () => chat);

  @override
  Future<void> report(String introductionId, TasteReportReason reason) =>
      _answer('report $introductionId ${reason.name}', () {});

  /// The first [likes] cards liked, then "not for me" up to [count].
  void answerCards(int count, {int likes = 0}) {
    for (final (i, card) in cards.take(count).indexed) {
      kept[card.id] = TasteCardAnswer(
        cardId: card.id,
        answer: i < likes ? TasteAnswer.like : TasteAnswer.pass,
      );
    }
  }
}

/// The area of the signed-in account.
List<Override> tasteOverrides(
  TasteRepository repository, {
  String account = 'a',
}) => [
  tasteAccountProvider.overrideWithValue(account),
  tasteRepositoryProvider.overrideWithValue(repository),
];
