import 'dart:async';

import 'package:flutter_riverpod/flutter_riverpod.dart';

import '../../../core/errors/relay_failure.dart';
import '../data/taste_repository.dart';
import '../domain/taste_models.dart';
import 'taste_access_controller.dart';
import 'taste_result.dart';
import 'taste_unsaved.dart';

sealed class IntroductionView {
  const IntroductionView();
}

final class IntroductionLoading extends IntroductionView {
  const IntroductionLoading();
}

final class IntroductionFailed extends IntroductionView {
  const IntroductionFailed(this.failure);

  final RelayFailure failure;
}

final class IntroductionNone extends IntroductionView {
  const IntroductionNone(this.reason);

  final NoIntroduction reason;
}

final class IntroductionOpen extends IntroductionView {
  const IntroductionOpen(this.introduction, {this.busy = false});

  final TasteIntroduction introduction;

  /// Whether a reply or report is on its way.
  final bool busy;
}

/// Both said yes. The chat is an ordinary one.
final class IntroductionMatched extends IntroductionView {
  const IntroductionMatched(this.nickname, this.conversationId);

  final String nickname;
  final String conversationId;
}

final class IntroductionReported extends IntroductionView {
  const IntroductionReported();
}

final introductionProvider =
    NotifierProvider.autoDispose<IntroductionController, IntroductionView>(
      IntroductionController.new,
    );

class IntroductionController extends Notifier<IntroductionView> {
  /// Counts requests and restarts: a late answer changes nothing.
  int _request = 0;

  /// What decides whether there can be an introduction; null for somebody who
  /// is not a member.
  static (String, bool, bool)? _choices(TasteAccessState state) =>
      switch (state) {
        TasteAccessReady(access: TasteMember(:final membership)) => (
          membership.id,
          membership.paused,
          membership.introductions,
        ),
        _ => null,
      };

  @override
  IntroductionView build() {
    ref.watch(tasteRepositoryProvider);
    final choices = ref.watch(tasteAccessProvider.select(_choices));
    ref.onDispose(() => _request += 1);
    if (choices == null) return const IntroductionLoading();
    // The person who said yes first learns of the match from the server: every
    // time the access was read again, this is too.
    ref.listen(tasteAccessProvider, (_, access) {
      if (access case TasteAccessReady(changing: false)
          when _choices(access) == choices) {
        refresh();
      }
    });
    unawaited(_load());
    return const IntroductionLoading();
  }

  /// Reads again and leaves what is shown until the answer is there, or when
  /// there is none.
  void refresh() {
    if (state case IntroductionLoading() || IntroductionOpen(busy: true)) {
      return;
    }
    unawaited(_load(quiet: true));
  }

  /// Reads again for a page that asks by itself every now and then. What is
  /// shown stays when that fails, or when [wanted] says no by the time the
  /// answer is there. Only a refusal has the access read again, as anywhere
  /// else. Returns false for a failure, so that the page can wait longer.
  Future<bool> look({required bool Function() wanted}) async {
    if (state case IntroductionLoading() || IntroductionOpen(busy: true)) {
      return true;
    }
    return _load(quiet: true, wanted: wanted);
  }

  /// Returns false when the read failed.
  Future<bool> _load({bool quiet = false, bool Function()? wanted}) async {
    final request = ++_request;
    bool dropped() => request != _request || !(wanted?.call() ?? true);
    try {
      final answer = await ref.read(tasteRepositoryProvider).introduction();
      if (dropped()) return true;
      _known(answer.introduction?.id);
      state = switch (answer) {
        (
          introduction: TasteIntroduction(
            :final nickname,
            conversationId: final chat?,
          ),
          reason: _,
        ) =>
          IntroductionMatched(nickname, chat),
        (introduction: final open?, reason: _) => IntroductionOpen(open),
        (introduction: null, :final reason) => IntroductionNone(
          reason ?? NoIntroduction.unknown,
        ),
      };
      return true;
    } on Object catch (error) {
      if (dropped()) return false;
      final failure = tasteFailure(error);
      if (!quiet) state = IntroductionFailed(failure);
      // A quiet read that followed the access asks for it no second time.
      if ((!quiet || wanted != null) && tasteIsOutdated(failure)) {
        unawaited(ref.read(tasteAccessProvider.notifier).refresh());
      }
      return false;
    }
  }

  void _known(String? introductionId) =>
      ref
              .read(tasteUnsavedProvider(ref.read(tasteAccountProvider)))
              .introduction =
          introductionId;

  void reload() {
    state = const IntroductionLoading();
    unawaited(_load());
  }

  /// Answers, or changes the answer to, the introduction with this ID.
  Future<TasteResult?> reply(String id, IntroductionReply reply) async {
    if (state case IntroductionOpen(:final introduction)
        when introduction.reply != reply) {
      return _ask(id, (repository) async {
        final chat = await repository.reply(id, reply);
        return chat == null
            ? IntroductionOpen(
                TasteIntroduction(
                  id: id,
                  nickname: introduction.nickname,
                  shared: introduction.shared,
                  closesAt: introduction.closesAt,
                  reply: reply,
                ),
              )
            : IntroductionMatched(introduction.nickname, chat);
      });
    }
    return null;
  }

  /// Reports, and so blocks, the person of the introduction with this ID.
  Future<TasteResult?> report(String id, TasteReportReason reason) =>
      _ask(id, (repository) async {
        await repository.report(id, reason);
        _known(null);
        return const IntroductionReported();
      });

  /// Runs one request at a time and shows what [ask] returns.
  Future<TasteResult?> _ask(
    String id,
    Future<IntroductionView> Function(TasteRepository repository) ask,
  ) async {
    final current = state;
    if (current is! IntroductionOpen ||
        current.busy ||
        current.introduction.id != id) {
      return null;
    }
    final request = ++_request;
    // Somebody who closes the page still hears that a report failed (UIA-024).
    final kept = ref.keepAlive();
    state = IntroductionOpen(current.introduction, busy: true);
    TasteResult result = const TasteDone();
    IntroductionView? next;
    try {
      next = await ask(ref.read(tasteRepositoryProvider));
    } on Object catch (error) {
      result = TasteFailed(tasteFailure(error));
    }
    if (request != _request) return null;
    if (result case TasteFailed(:final failure) when tasteIsOutdated(failure)) {
      reload();
    } else {
      state = next ?? IntroductionOpen(current.introduction);
    }
    kept.close();
    return result;
  }
}
