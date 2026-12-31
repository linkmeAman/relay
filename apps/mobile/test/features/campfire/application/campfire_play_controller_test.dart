import 'dart:async';

import 'package:fake_async/fake_async.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:relay/core/errors/relay_failure.dart';
import 'package:relay/features/campfire/application/campfire_play_controller.dart';
import 'package:relay/features/campfire/application/campfire_play_state.dart';
import 'package:relay/features/campfire/application/campfire_providers.dart';
import 'package:relay/features/campfire/data/campfire_repository.dart';
import 'package:relay/features/campfire/domain/campfire_game.dart';

import '../../../support/campfire_fakes.dart';

class _WeekRepository extends FakeCampfireRepository {
  @override
  Future<CampfireGame> save(
    String puzzleId,
    List<FireCell> cells,
    Duration active,
  ) async {
    final game = await super.save(puzzleId, cells, active);
    if (game.isSolved) solved = [DateTime(2026, 12, 31)];
    return game;
  }
}

/// One open puzzle whose clock the test moves.
class _Play {
  _Play(this.async, {FakeCampfireRepository? repository})
    : repository = repository ?? FakeCampfireRepository() {
    container = ProviderContainer(
      overrides: campfireOverrides(
        this.repository,
        elapsed: () => async.elapsed,
      ),
    );
    listening = container.listen(provider, (_, _) {});
    controller = container.read(provider.notifier)..setInSight(true);
    async.flushMicrotasks();
  }

  final FakeAsync async;
  final FakeCampfireRepository repository;
  late final ProviderContainer container;
  late final ProviderSubscription<CampfireState> listening;
  late final CampfirePlayController controller;

  final provider = campfirePlayProvider(campfireDailyId);

  CampfirePlay get play => container.read(provider) as CampfirePlay;
  CampfireGame get game => play.game;
}

void _test(String name, void Function(FakeAsync async) body) =>
    test(name, () => fakeAsync(body));

void main() {
  _test('a tap goes from empty to cross, fire and empty', (async) {
    final page = _Play(async);
    for (final expected in [FireCell.mark, FireCell.fire, FireCell.empty]) {
      page.controller.tap(10);
      expect(page.game.cells[10], expected);
      async.flushMicrotasks();
      expect(page.repository.saves.last.cells[10], expected);
    }
    page.container.dispose();
  });

  _test('a fire is set at once, and only once', (async) {
    final page = _Play(async)..controller.setFire(4);
    async.flushMicrotasks();
    expect(page.game.cells[4], FireCell.fire);
    final saves = page.repository.saves.length;
    page.controller.setFire(4);
    async.flushMicrotasks();
    expect(page.repository.saves, hasLength(saves));
    page.container.dispose();
  });

  _test('fast taps during a save lose nothing', (async) {
    final page = _Play(async);
    final gate = page.repository.gate = Completer<void>();
    for (final cell in [1, 2, 3, 4, 5]) {
      page.controller.tap(cell);
      async.flushMicrotasks();
    }
    // One save is on its way; the others wait and go together.
    expect(page.repository.saves, hasLength(1));
    page.repository.gate = null;
    gate.complete();
    async.flushMicrotasks();
    expect(page.repository.saves, hasLength(2));
    final kept = page.repository.games[campfireDailyId]!.cells;
    expect(kept, page.game.cells);
    expect(page.game.filled, 5);
    page.container.dispose();
  });

  _test('leaving during a save still keeps the last change', (async) {
    final page = _Play(async);
    final gate = page.repository.gate = Completer<void>();
    page.controller
      ..tap(1)
      ..tap(2)
      ..setInSight(false);
    page.listening.close();
    async.elapse(const Duration(seconds: 1));
    page.repository.gate = null;
    gate.complete();
    async.flushMicrotasks();
    expect(page.repository.games[campfireDailyId]!.filled, 2);
    page.container.dispose();
  });

  _test('the engine tells the wrong fires', (async) {
    final page = _Play(async)
      ..controller.setFire(0)
      ..controller.setFire(3);
    async.flushMicrotasks();
    expect(page.game.conflicts, containsAll([0, 3]));
    page.controller.tap(3);
    async.flushMicrotasks();
    expect(page.game.conflicts, isEmpty);
    page.container.dispose();
  });

  _test('nightBroken updates from save and hint', (async) {
    final repository = FakeCampfireRepository()
      ..games[campfireDailyId] = campfireGame(night: RainNight([1]));
    final page = _Play(async, repository: repository)..controller.setFire(1);
    async.flushMicrotasks();
    expect(page.game.nightBroken, isTrue);
    expect(page.game.conflicts, {1});
    page.controller.hint();
    async.flushMicrotasks();
    expect(page.game.nightBroken, isFalse);
    expect(page.game.conflicts, isEmpty);
    page.container.dispose();
  });

  _test('undo goes back step by step, also over Clear', (async) {
    final page = _Play(async);
    expect(page.play.canUndo, isFalse);
    page.controller
      ..tap(1)
      ..tap(1)
      ..tap(2)
      ..clear();
    expect(page.game.filled, 0);
    page.controller.undo();
    expect(page.game.filled, 2);
    page.controller.undo();
    expect(page.game.cells[1], FireCell.fire);
    page.controller.undo();
    expect(page.game.cells[1], FireCell.mark);
    page.controller.undo();
    expect(page.game.filled, 0);
    expect(page.play.canUndo, isFalse);
    page.controller.undo();
    async.flushMicrotasks();
    expect(page.repository.games[campfireDailyId]!.filled, 0);
    page.container.dispose();
  });

  _test('a hint works on the newest board and can be undone', (async) {
    final page = _Play(async);
    page.controller
      ..setFire(6)
      ..hint();
    expect(page.play.hinting, isTrue);
    // The board waits for the hint.
    page.controller.tap(20);
    expect(page.game.cells[20], FireCell.empty);
    async.flushMicrotasks();
    // Square 6 was wrong, so it goes first.
    expect(page.play.hint, isA<RemoveFire>());
    expect(page.game.cells[6], FireCell.empty);
    expect(page.game.hints, 1);

    page.controller.hint();
    async.flushMicrotasks();
    expect(page.play.hint, isA<PlaceFire>());
    expect(page.game.cells[solutionOf(7).first], FireCell.fire);
    expect(page.game.hints, 2);

    page.controller.undo();
    async.flushMicrotasks();
    expect(page.play.hint, isNull);
    expect(page.game.filled, 0);
    expect(page.game.hints, 2);
    page.container.dispose();
  });

  _test('the timer runs only in sight and goes on where it stood', (async) {
    final page = _Play(async);
    async.elapse(const Duration(milliseconds: 2500));
    expect(page.game.seconds, 2);
    page.controller.setInSight(false);
    async.elapse(const Duration(minutes: 5));
    expect(page.game.seconds, 2);
    expect(
      page.repository.games[campfireDailyId]!.active,
      const Duration(milliseconds: 2500),
    );
    page.controller.setInSight(true);
    async.elapse(const Duration(milliseconds: 499));
    expect(page.game.seconds, 2);
    async.elapse(const Duration(milliseconds: 1));
    expect(page.game.seconds, 3);
    page.container.dispose();
  });

  _test('a saved game goes on', (async) {
    final repository = FakeCampfireRepository()
      ..games[campfireDailyId] = campfireGame(
        marks: [1, 2],
        active: const Duration(seconds: 84),
        hints: 1,
      );
    final page = _Play(async, repository: repository);
    expect(page.game.filled, 2);
    async.elapse(const Duration(seconds: 1));
    expect(page.game.seconds, 85);
    page.container.dispose();
  });

  _test('the last fire solves it: the timer stops and nothing changes', (
    async,
  ) {
    final page = _Play(async);
    async.elapse(const Duration(seconds: 9));
    solutionOf(7).forEach(page.controller.setFire);
    async.flushMicrotasks();
    expect(page.game.isSolved, isTrue);
    expect(page.game.seconds, 9);
    final saves = page.repository.saves.length;
    page.controller
      ..tap(1)
      ..clear()
      ..undo()
      ..hint()
      ..setInSight(false);
    async.elapse(const Duration(seconds: 9));
    expect(page.game.seconds, 9);
    expect(page.repository.saves, hasLength(saves));
    expect(page.repository.hintCalls, 0);
    page.container.dispose();
  });

  _test('a final fire wins over undo while its save is pending', (async) {
    final page = _Play(async);
    final solution = solutionOf(7);
    for (final cell in solution.take(solution.length - 1)) {
      page.controller.setFire(cell);
      async.flushMicrotasks();
    }
    async.elapse(const Duration(seconds: 9));
    final gate = page.repository.gate = Completer<void>();
    page.controller.setFire(solution.last);
    async.flushMicrotasks();
    final saves = page.repository.saves.length;
    page.controller.undo();
    expect(page.game.cells[solution.last], FireCell.empty);
    page.repository.gate = null;
    gate.complete();
    async.flushMicrotasks();
    expect(page.game.isSolved, isTrue);
    expect(page.game.cells[solution.last], FireCell.fire);
    expect(page.game.seconds, 9);
    async.elapse(const Duration(seconds: 9));
    expect(page.game.seconds, 9);
    expect(page.repository.saves, hasLength(saves));
    page.container.dispose();
  });

  _test('a failed save is told, and Retry keeps the board', (async) {
    final page = _Play(async);
    page.repository.failure = const RelayFailure(RelayErrorCode.storage);
    page.controller.tap(1);
    async.flushMicrotasks();
    expect(page.play.trouble, CampfireTrouble.save);
    expect(page.game.filled, 1);
    page.repository.failure = null;
    page.controller.retry();
    async.flushMicrotasks();
    expect(page.play.trouble, isNull);
    expect(page.repository.games[campfireDailyId]!.filled, 1);
    page.container.dispose();
  });

  _test('a hint after a failed save saves the board first', (async) {
    final page = _Play(async);
    page.repository.failure = const RelayFailure(RelayErrorCode.storage);
    page.controller.setFire(6);
    async.flushMicrotasks();
    page.repository.failure = null;
    page.controller.hint();
    async.flushMicrotasks();
    expect(page.play.hint, isA<RemoveFire>());
    expect(page.play.trouble, isNull);
    page.container.dispose();
  });

  _test('a failed hint frees the board', (async) {
    final page = _Play(async);
    page.repository.failure = const RelayFailure(RelayErrorCode.storage);
    page.controller.hint();
    async.flushMicrotasks();
    expect(page.play.trouble, CampfireTrouble.hint);
    expect(page.play.hinting, isFalse);
    page.repository.failure = null;
    page.controller.retry();
    async.flushMicrotasks();
    expect(page.play.hint, isA<PlaceFire>());
    page.container.dispose();
  });

  _test('asking again for a failed hint takes the old error away', (async) {
    final page = _Play(async);
    page.repository.failure = const RelayFailure(RelayErrorCode.storage);
    page.controller.hint();
    async.flushMicrotasks();
    expect(page.play.trouble, CampfireTrouble.hint);

    page.repository.failure = null;
    final gate = page.repository.gate = Completer<void>();
    page.controller.retry();
    async.flushMicrotasks();
    expect(page.play.hinting, isTrue);
    expect(page.play.trouble, isNull);

    gate.complete();
    async.flushMicrotasks();
    expect(page.play.hinting, isFalse);
    expect(page.play.hint, isA<PlaceFire>());
    page.container.dispose();
  });

  _test('a hint keeps the error of a board that is not saved', (async) {
    final page = _Play(async);
    page.repository.failure = const RelayFailure(RelayErrorCode.storage);
    page.controller.setFire(6);
    async.flushMicrotasks();
    expect(page.play.trouble, CampfireTrouble.save);

    page.repository.failure = null;
    final gate = page.repository.gate = Completer<void>();
    page.controller.hint();
    async.flushMicrotasks();
    expect(page.play.hinting, isTrue);
    expect(page.play.trouble, CampfireTrouble.save);

    gate.complete();
    async.flushMicrotasks();
    expect(page.play.trouble, isNull);
    page.container.dispose();
  });

  _test('a puzzle that does not open can be tried again', (async) {
    final repository = FakeCampfireRepository()
      ..failure = const RelayFailure(RelayErrorCode.storage);
    final page = _Play(async, repository: repository);
    expect(page.container.read(page.provider), isA<CampfireFailed>());
    repository.failure = null;
    page.controller.reload();
    expect(page.container.read(page.provider), isA<CampfireLoading>());
    async.flushMicrotasks();
    expect(page.game.size, 7);
    // It is in sight, so its timer runs.
    async.elapse(const Duration(seconds: 2));
    expect(page.game.seconds, 2);
    page.container.dispose();
  });

  group('today', () {
    _test('turns to the next puzzle at midnight', (async) {
      final repository = FakeCampfireRepository();
      final start = DateTime(2026, 12, 31, 23, 59);
      final container = ProviderContainer(
        overrides: campfireOverrides(
          repository,
          clock: () => start.add(async.elapsed),
        ),
      )..listen(campfireTodayProvider, (_, _) {});
      async.flushMicrotasks();
      expect(
        container.read(campfireTodayProvider).value?.puzzleId,
        'd-2026-12-31',
      );
      async.elapse(const Duration(minutes: 2));
      expect(
        container.read(campfireTodayProvider).value?.puzzleId,
        'd-2027-01-01',
      );
      container.dispose();
    });

    _test('follows a phone that gets another time zone', (async) {
      var now = DateTime(2026, 12, 31, 15);
      final container = ProviderContainer(
        overrides: campfireOverrides(
          FakeCampfireRepository(),
          clock: () => now,
        ),
      )..listen(campfireTodayProvider, (_, _) {});
      async.flushMicrotasks();
      now = DateTime(2027, 1, 1, 2);
      async.elapse(const Duration(minutes: 1));
      expect(
        container.read(campfireTodayProvider).value?.puzzleId,
        'd-2027-01-01',
      );
      container.dispose();
    });

    _test('follows what is done on the page', (async) {
      final page = _Play(async);
      page.container.listen(campfireTodayProvider, (_, _) {});
      async.flushMicrotasks();
      page.controller.tap(1);
      async.elapse(const Duration(milliseconds: 10));
      expect(page.container.read(campfireTodayProvider).value?.filled, 1);
      page.container.dispose();
    });
  });

  test('a week starts on Monday, also across a new year', () async {
    final repository = FakeCampfireRepository()
      ..solved = [
        DateTime(2026, 12, 27),
        DateTime(2026, 12, 28),
        DateTime(2027),
      ];
    final container = ProviderContainer(
      overrides: campfireOverrides(repository),
    );
    addTearDown(container.dispose);
    final week = await container.read(
      campfireWeekProvider(DateTime(2027)).future,
    );
    expect(week.first.day, DateTime(2026, 12, 28));
    expect(week.last.day, DateTime(2027, 1, 3));
    expect(
      [for (final day in week) day.solved],
      [true, false, false, false, true, false, false],
    );
  });

  _test('a watched week refreshes when a daily puzzle is solved', (async) {
    final page = _Play(async, repository: _WeekRepository());
    final week = campfireWeekProvider(DateTime(2027));
    page.container.listen(week, (_, _) {});
    async.flushMicrotasks();
    expect(page.container.read(week).value![3].solved, isFalse);

    solutionOf(7).forEach(page.controller.setFire);
    async.elapse(const Duration(milliseconds: 10));
    expect(page.game.isSolved, isTrue);
    expect(page.container.read(week).value![3].solved, isTrue);
    page.container.dispose();
  });

  group('How to play opens by itself', () {
    test('resets only when the account repository changes', () async {
      var repository = FakeCampfireRepository();
      final container = ProviderContainer(
        overrides: [
          campfireRepositoryProvider.overrideWith((ref) => repository),
          campfireClockProvider.overrideWithValue(() => campfireDay),
        ],
      );
      addTearDown(container.dispose);
      final help = container.read(campfireHelpProvider.notifier);
      help.markShown();
      container.invalidate(campfireClockProvider);
      expect(await help.isWanted(campfireGame()), isFalse);
      expect(container.read(campfireHelpProvider), isTrue);

      repository = FakeCampfireRepository();
      container.invalidate(campfireRepositoryProvider);
      expect(container.read(campfireHelpProvider), isFalse);
      expect(await help.isWanted(campfireGame()), isTrue);
    });

    test('a pending help request cannot answer for a new account', () async {
      final first = FakeCampfireRepository()..daysGate = Completer<void>();
      var repository = first;
      final container = ProviderContainer(
        overrides: [
          campfireRepositoryProvider.overrideWith((ref) => repository),
          campfireClockProvider.overrideWithValue(() => campfireDay),
        ],
      );
      addTearDown(container.dispose);
      final help = container.read(campfireHelpProvider.notifier);
      final oldRequest = help.isWanted(campfireGame());
      repository = FakeCampfireRepository();
      container.invalidate(campfireRepositoryProvider);
      expect(container.read(campfireHelpProvider), isFalse);
      first.daysGate!.complete();
      expect(await oldRequest, isFalse);
      expect(await help.isWanted(campfireGame()), isTrue);
    });

    Future<bool> wanted(
      FakeCampfireRepository repository,
      CampfireGame game,
    ) async {
      final container = ProviderContainer(
        overrides: campfireOverrides(repository),
      );
      addTearDown(container.dispose);
      final help = container.read(campfireHelpProvider.notifier);
      final wanted = await help.isWanted(game);
      expect(await help.isWanted(game), wanted, reason: 'until it was shown');
      help.markShown();
      expect(await help.isWanted(game), isFalse, reason: 'only once');
      return wanted;
    }

    test('for somebody new', () async {
      expect(await wanted(FakeCampfireRepository(), campfireGame()), isTrue);
    });
    test('but not in a game that goes on', () async {
      expect(
        await wanted(FakeCampfireRepository(), campfireGame(marks: [1])),
        isFalse,
      );
    });
    test('and not after a solved day', () async {
      final repository = FakeCampfireRepository()
        ..solved = [DateTime(2026, 12, 30)];
      expect(await wanted(repository, campfireGame()), isFalse);
    });
    test('or when that is not known', () async {
      final repository = FakeCampfireRepository()
        ..failure = const RelayFailure(RelayErrorCode.storage);
      expect(await wanted(repository, campfireGame()), isFalse);
    });
  });
}
