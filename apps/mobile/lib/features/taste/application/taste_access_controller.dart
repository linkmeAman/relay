import 'dart:async';

import 'package:flutter_riverpod/flutter_riverpod.dart';

import '../../../core/errors/relay_failure.dart';
import '../data/taste_repository.dart';
import '../domain/taste_models.dart';
import 'taste_result.dart';
import 'taste_unsaved.dart';

/// Today, replaceable in tests.
final tasteClockProvider = Provider<DateTime Function()>((ref) => DateTime.now);

/// What the first screen shows; every other screen of the area needs the
/// [TasteMember] or [TasteNewcomer] in it.
sealed class TasteAccessState {
  const TasteAccessState();
}

final class TasteAccessLoading extends TasteAccessState {
  const TasteAccessLoading();
}

final class TasteAccessFailed extends TasteAccessState {
  const TasteAccessFailed(this.failure);

  final RelayFailure failure;
}

final class TasteAccessReady extends TasteAccessState {
  const TasteAccessReady(this.access, {this.changing = false});

  final TasteAccess access;

  /// Whether a change is on its way. Until it is answered nothing else can be
  /// changed, and [access] shows what the server confirmed last.
  final bool changing;
}

final tasteAccessProvider =
    NotifierProvider.autoDispose<TasteAccessController, TasteAccessState>(
      TasteAccessController.new,
    );

class TasteAccessController extends Notifier<TasteAccessState> {
  /// Counts requests and restarts: a late answer of an old account, or one
  /// that a newer request replaced, changes nothing.
  int _request = 0;

  late TasteUnsaved _unsaved;

  @override
  TasteAccessState build() {
    ref.watch(tasteRepositoryProvider);
    _unsaved = ref.watch(tasteUnsavedProvider(ref.watch(tasteAccountProvider)));
    ref.onDispose(() => _request += 1);
    unawaited(_read());
    return const TasteAccessLoading();
  }

  Future<RelayFailure?> _read({bool keepShown = false}) async {
    final request = ++_request;
    final known = _unsaved.introduction;
    try {
      final access = await _ask(ref.read(tasteRepositoryProvider), _unsaved);
      if (request != _request) return null;
      // Kept although the introduction may never be opened, so that it can be
      // reported when a later read fails. None means that it has ended. What
      // its own page or a report has set meanwhile is newer.
      if (access case TasteMember(:final introductionId)
          when _unsaved.introduction == known) {
        _unsaved.introduction = introductionId;
      }
      state = TasteAccessReady(access);
      return null;
    } on Object catch (error) {
      if (request != _request) return null;
      final failure = tasteFailure(error);
      state = switch (state) {
        TasteAccessReady(:final access) when keepShown => TasteAccessReady(
          _closed(access),
        ),
        _ => TasteAccessFailed(failure),
      };
      return failure;
    }
  }

  /// What is left of the area when the access can't be read again: nothing of
  /// it is shown, and what the person had can still be left and reported
  /// (ADR-066, ADR-069).
  TasteUnavailable _closed(TasteAccess access) => switch (access) {
    TasteMember(:final membership) => TasteUnavailable(
      leaveId: membership.id,
      introductionId: _unsaved.introduction,
      retry: true,
    ),
    TasteUnavailable(:final leaveId, :final introductionId) => TasteUnavailable(
      leaveId: leaveId,
      introductionId: introductionId,
      retry: true,
    ),
    TasteNewcomer() || TasteRefused() => const TasteUnavailable(retry: true),
  };

  /// Reads the access, or first sends the refusal that the server lacks.
  static Future<TasteAccess> _ask(
    TasteRepository repository,
    TasteUnsaved unsaved,
  ) async {
    final refusal = unsaved.refusal;
    if (refusal == null) return repository.access();
    var failure = const RelayFailure(RelayErrorCode.stale);
    TasteAccess access;
    try {
      access = await repository.join(
        after: refusal.after,
        adult: false,
        introductions: false,
        profile: null,
      );
    } on Object catch (error) {
      failure = tasteFailure(error);
      if (!tasteIsOutdated(failure)) rethrow;
      access = await repository.access();
    }
    switch (access) {
      case TasteNewcomer(:final newest):
        // Another phone joined and left before: nothing was stored yet.
        unsaved.refusal = (after: newest);
        throw failure;
      case TasteUnavailable():
        break; // Not stored either. It goes out when the area opens again.
      case TasteRefused() || TasteMember():
        unsaved.refusal = null;
    }
    return access;
  }

  void reload() {
    state = const TasteAccessLoading();
    unawaited(_read());
  }

  /// Reads again and leaves what is shown until the answer is there. Returns
  /// why that failed; the area is then not available.
  Future<RelayFailure?> refresh() async {
    final current = state;
    switch (current) {
      case TasteAccessLoading() || TasteAccessReady(changing: true):
        return null;
      case TasteAccessFailed():
        reload();
        return null;
      case TasteAccessReady():
        return _read(keepShown: true);
    }
  }

  Future<TasteResult?> join({
    required TasteProfile profile,
    required bool introductions,
  }) async {
    final current = state;
    if (current case TasteAccessReady(access: TasteNewcomer(:final newest))) {
      return _change(
        (repository) => repository.join(
          after: newest,
          adult: true,
          introductions: introductions,
          profile: profile,
        ),
      );
    }
    return null;
  }

  /// The person is not an adult. The date it follows from never gets here.
  void refuse() {
    if (state case TasteAccessReady(
      access: TasteNewcomer(:final newest),
      changing: false,
    )) {
      _unsaved.refusal = (after: newest);
      reload();
    }
  }

  /// [membership] is the one the person saw while choosing.
  Future<TasteResult?> updateProfile(
    TasteMembership membership,
    TasteProfile profile,
  ) => _changeMembership(
    membership,
    (repository) => repository.updateProfile(membership, profile),
  );

  Future<TasteResult?> setPaused(TasteMembership membership, bool paused) =>
      _changeMembership(
        membership,
        (repository) => repository.setPaused(membership, paused),
      );

  Future<TasteResult?> setIntroductions(
    TasteMembership membership,
    bool introductions,
  ) => _changeMembership(
    membership,
    (repository) => repository.setIntroductions(membership, introductions),
  );

  Future<TasteResult?> _changeMembership(
    TasteMembership membership,
    Future<TasteMembership> Function(TasteRepository repository) ask,
  ) async {
    final current = state;
    if (current case TasteAccessReady(:final TasteMember access)
        when access.membership.id == membership.id) {
      return _change(
        (repository) async => TasteMember(
          membership: await ask(repository),
          answered: access.answered,
        ),
      );
    }
    return null;
  }

  /// Leaves the membership with this ID, also when the area is closed to this
  /// person by now (ADR-069).
  Future<TasteResult?> leave(String membershipId) async {
    final current = state;
    if (current is! TasteAccessReady) return null;
    final open = switch (current.access) {
      TasteMember(:final membership) => membership.id,
      TasteUnavailable(:final leaveId) => leaveId,
      _ => null,
    };
    if (open != membershipId) return null;
    final unsaved = _unsaved;
    return _change((repository) async {
      await repository.leave(membershipId);
      unsaved.forgetAnswers(membershipId);
      return null;
    });
  }

  /// Reports, and so blocks, the person of an introduction that is still open
  /// after the area closed to this person (ADR-069).
  Future<TasteResult?> report(
    String introductionId,
    TasteReportReason reason,
  ) async {
    if (state
        case TasteAccessReady(
          access: TasteUnavailable(:final leaveId, introductionId: final open),
        )
        when open == introductionId) {
      final unsaved = _unsaved;
      final result = await _change((repository) async {
        await repository.report(introductionId, reason);
        unsaved.introduction = null;
        return TasteUnavailable(leaveId: leaveId, retry: true);
      });
      // Read again behind what is left: if that fails, leaving stays possible.
      if (result is TasteDone && ref.mounted) unawaited(refresh());
      return result;
    }
    return null;
  }

  /// Runs one change at a time. [ask] returns the new state, or null to have
  /// it read from the server.
  Future<TasteResult?> _change(
    Future<TasteAccess?> Function(TasteRepository repository) ask,
  ) async {
    final current = state;
    if (current is! TasteAccessReady || current.changing) return null;
    // An older read must not replace the result.
    final request = ++_request;
    // Somebody who leaves the area and comes back still finds the change, and
    // can't start another one meanwhile (UIA-024).
    final kept = ref.keepAlive();
    state = TasteAccessReady(current.access, changing: true);
    TasteResult result = const TasteDone();
    try {
      final access = await ask(ref.read(tasteRepositoryProvider));
      if (request != _request) return null;
      if (access == null) {
        reload();
      } else {
        state = TasteAccessReady(access);
      }
    } on Object catch (error) {
      if (request != _request) return null;
      final failure = tasteFailure(error);
      if (tasteIsOutdated(failure)) {
        reload();
      } else {
        state = TasteAccessReady(current.access);
      }
      result = TasteFailed(failure);
    }
    kept.close();
    return result;
  }
}
