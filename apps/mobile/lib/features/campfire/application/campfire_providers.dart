import 'dart:async';
import 'dart:math';

import 'package:flutter_riverpod/flutter_riverpod.dart';

import '../data/campfire_repository.dart';
import '../data/guest_campfire_repository.dart';
import '../domain/campfire_game.dart';

final guestCampfireAvailableProvider = Provider<bool>(
  (ref) => ref.watch(guestCampfireProvider) != null,
);

final guestCampfireActionsProvider = Provider<GuestCampfireActions>(
  GuestCampfireActions.new,
);

class GuestCampfireActions {
  const GuestCampfireActions(this._ref);

  final Ref _ref;

  /// Whether the guest's puzzles are the open ones.
  bool get areOpen => identical(
    _ref.read(campfireRepositoryProvider),
    _ref.read(guestCampfireProvider)?.games,
  );

  Future<void> clear() async {
    await _ref.read(guestCampfireProvider)!.clear();
    _ref.read(guestRecoveryProvider.notifier)._cleared();
  }
}

/// Whether to tell the player that earlier guest progress was lost. The engine
/// says it only once, so it is kept here, for every guest page, until the player
/// confirms it.
final guestRecoveryProvider = NotifierProvider<GuestRecovery, bool>(
  GuestRecovery.new,
);

class GuestRecovery extends Notifier<bool> {
  Future<void>? _asking;
  int _clears = 0;

  @override
  bool build() => false;

  /// Asks the engine. Callers at the same time share one request.
  Future<void> ask() => _asking ??= _ask();

  Future<void> _ask() async {
    final clears = _clears;
    try {
      final taken =
          await ref.read(guestCampfireProvider)?.takeRecoveryNotice() ?? false;
      if (taken && clears == _clears) state = true;
    } on Object {
      // Opening the puzzle reports the store failure.
    } finally {
      _asking = null;
    }
  }

  void confirm() => state = false;

  void _cleared() {
    _clears += 1;
    state = false;
  }
}

/// The wall clock, for which day it is.
final campfireClockProvider = Provider<DateTime Function()>(
  (ref) => DateTime.now,
);

/// Time that only runs forward, for the timer: the phone's clock can be set.
final campfireElapsedProvider = Provider<Duration Function()>((ref) {
  final watch = Stopwatch()..start();
  return () => watch.elapsed;
});

final campfireRandomProvider = Provider<Random>((ref) => Random());

/// The ID of today's puzzle at the time of the call.
final campfireDailyIdProvider = Provider<String Function()>((ref) {
  final repository = ref.watch(campfireRepositoryProvider);
  final now = ref.watch(campfireClockProvider);
  return () => repository.dailyId(now());
});

/// Today's puzzle with what was done, for the tile on Chats. It turns to the
/// next one at midnight, and within a minute when the phone gets another time
/// or time zone.
final campfireTodayProvider = FutureProvider.autoDispose<CampfireGame>((
  ref,
) async {
  final repository = ref.watch(campfireRepositoryProvider);
  final clock = ref.watch(campfireClockProvider);
  final today = repository.dailyId(clock());
  late Timer check;
  void wait() {
    final now = clock();
    final midnight = DateTime(now.year, now.month, now.day + 1).difference(now);
    const minute = Duration(minutes: 1);
    check = Timer(midnight < minute ? midnight : minute, () {
      if (repository.dailyId(clock()) == today) {
        wait();
      } else {
        ref.invalidateSelf();
      }
    });
  }

  wait();
  ref.onDispose(() => check.cancel());
  return repository.open(today);
}, retry: (_, _) => null);

/// The days of one week, Monday first, and which of them are solved.
typedef CampfireWeek = List<({DateTime day, bool solved})>;

/// The week around a day. It starts on Monday everywhere, because the daily
/// puzzles grow from Monday to Sunday.
final campfireWeekProvider = FutureProvider.autoDispose
    .family<CampfireWeek, DateTime>((ref, day) async {
      final days = [
        for (var i = 1; i <= DateTime.daysPerWeek; i++)
          DateTime(day.year, day.month, day.day - day.weekday + i),
      ];
      final solved = await ref
          .watch(campfireRepositoryProvider)
          .solvedDays(days.first, days.last);
      return [
        for (final day in days)
          (
            day: day,
            solved: solved.any(
              (other) =>
                  other.year == day.year &&
                  other.month == day.month &&
                  other.day == day.day,
            ),
          ),
      ];
    }, retry: (_, _) => null);

/// Whether "How to play" has been open since the app started. It is
/// kept while the app runs (UIA-024), or somebody who only practises would get
/// it with every new puzzle.
final campfireHelpProvider = NotifierProvider<CampfireHelp, bool>(
  CampfireHelp.new,
);

class CampfireHelp extends Notifier<bool> {
  int _generation = 0;

  @override
  bool build() {
    ref.watch(campfireRepositoryProvider);
    _generation += 1;
    return false;
  }

  /// Whether to explain the game: the person never solved a daily puzzle and
  /// has done nothing in [game]. There is no stored "seen" for it.
  Future<bool> isWanted(CampfireGame game) async {
    if (state || !game.isUntouched) return false;
    final generation = _generation;
    try {
      final solved = await ref
          .read(campfireRepositoryProvider)
          .solvedDays(DateTime(2026), ref.read(campfireClockProvider)());
      return ref.mounted &&
          generation == _generation &&
          !state &&
          solved.isEmpty;
    } on Object {
      return false;
    }
  }

  /// The person has it in front of them, by itself or with the help button.
  void markShown() => state = true;
}
