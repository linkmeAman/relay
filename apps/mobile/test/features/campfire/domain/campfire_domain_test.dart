import 'package:flutter_test/flutter_test.dart';
import 'package:relay/features/campfire/domain/campfire_game.dart';
import 'package:relay/features/campfire/domain/campfire_puzzle.dart';
import 'package:relay/features/campfire/domain/campfire_rules.dart';

import '../../../support/campfire_fakes.dart';

void main() {
  group('puzzle IDs', () {
    test('a daily one has its day', () {
      final puzzle = CampfirePuzzle.parse('d-2026-12-31');
      expect(puzzle, isA<DailyCampfire>());
      final daily = puzzle! as DailyCampfire;
      expect(daily.day, DateTime(2026, 12, 31));
      expect(daily.isOn(DateTime(2026, 12, 31, 23, 59)), isTrue);
      expect(daily.isOn(DateTime(2027)), isFalse);
    });

    test('a practice one has number and size, and writes the same ID', () {
      final puzzle = CampfirePuzzle.parse('p-48213-7')! as PracticeCampfire;
      expect((puzzle.number, puzzle.size), (48213, 7));
      expect(puzzle.id, 'p-48213-7');
    });

    test('anything else has no name', () {
      for (final id in [
        '',
        'd-2026-02-31',
        'd-2026-13-01',
        'd-2026-1-1',
        'p-1-5',
        'p-1-9',
        'p-123456789-6',
        'x-2026-12-31',
      ]) {
        expect(CampfirePuzzle.parse(id), isNull, reason: id);
      }
    });
  });

  group('game', () {
    test('its lists cannot be changed from outside', () {
      final cells = campfireCells(6);
      final game = CampfireGame(
        puzzleId: 'p-1-6',
        size: 6,
        areas: areasOf(6),
        cells: cells,
      );
      cells[0] = FireCell.fire;
      expect(game.cells[0], FireCell.empty);
      expect(() => game.cells[0] = FireCell.fire, throwsUnsupportedError);
      expect(() => game.areas[0] = 3, throwsUnsupportedError);
      expect(() => game.conflicts.add(1), throwsUnsupportedError);
    });

    test('a new time keeps the same board object', () {
      final game = campfireGame();
      final later = game.copyWith(active: const Duration(seconds: 5));
      expect(later.cells, same(game.cells));
      expect(later.conflicts, same(game.conflicts));
      expect(later.seconds, 5);
    });

    test('a solved one took at least a second', () {
      expect(solvedCampfireGame(active: Duration.zero).seconds, 1);
      expect(campfireGame().seconds, 0);
    });

    test('is untouched only before anything was done', () {
      expect(campfireGame().isUntouched, isTrue);
      expect(campfireGame(marks: [3]).isUntouched, isFalse);
      expect(campfireGame(hints: 1).isUntouched, isFalse);
      expect(
        campfireGame(active: const Duration(seconds: 1)).isUntouched,
        isFalse,
      );
    });

    test('night is kept by copyWith and night cells cannot be mutated', () {
      // ignore: prefer_const_constructors
      expect(ClearNight(), const ClearNight());
      final rain = RainNight([2, 8]);
      expect(() => rain.cells.add(3), throwsUnsupportedError);
      final game = campfireGame(night: rain, nightBroken: true);
      final later = game.copyWith(active: const Duration(seconds: 4));
      expect(later.night, same(rain));
      expect(later.nightBroken, isTrue);
      expect(later.copyWith(nightBroken: false).nightBroken, isFalse);
    });
  });

  test('a hint is told by the fire that came or went', () {
    final before = campfireCells(6, fires: [1], marks: [2]);
    expect(
      CampfireHint.between(before, campfireCells(6, fires: [1, 9])),
      isA<PlaceFire>().having((hint) => hint.cell, 'cell', 9),
    );
    expect(
      CampfireHint.between(before, campfireCells(6, marks: [2])),
      isA<RemoveFire>().having((hint) => hint.cell, 'cell', 1),
    );
    expect(CampfireHint.between(before, before), isNull);
  });

  group('mistakes', () {
    // Two camps: the left three columns and the right three.
    final areas = [for (var cell = 0; cell < 36; cell++) cell % 6 ~/ 3];
    ({Set<int> cells, Set<CampfireRule> rules}) mistakes(
      List<int> fires, {
      Set<int>? conflicts,
      CampfireNight night = const ClearNight(),
      bool nightBroken = false,
    }) => campfireMistakes(
      size: 6,
      areas: areas,
      board: campfireCells(6, fires: fires),
      conflicts: conflicts ?? fires.toSet(),
      night: night,
      nightBroken: nightBroken,
    );

    test('name the rule', () {
      expect(mistakes([0, 5]).rules, {CampfireRule.row});
      expect(mistakes([0, 12]).rules, {CampfireRule.column, CampfireRule.camp});
      expect(mistakes([0, 14]).rules, {CampfireRule.camp});
      expect(mistakes([2, 9]).rules, {CampfireRule.touch});
      expect(mistakes([2, 9]).cells, {2, 9});
    });

    test('are only what the engine found', () {
      expect(mistakes([0, 5], conflicts: {}).cells, isEmpty);
    });

    test('leave out a fire that was taken away since', () {
      final result = mistakes([0], conflicts: {0, 5});
      expect(result.cells, isEmpty);
      expect(result.rules, isEmpty);
    });

    test('flag a single fire on a wet square when the engine does', () {
      final rain = RainNight([4]);
      final result = mistakes([4], night: rain, nightBroken: true);
      expect(result.cells, {4});
      expect(result.rules, {CampfireRule.wet});
      // Dropping another conflicting fire still keeps the wet fire flagged.
      final aloneAfterDrop = mistakes(
        [4],
        conflicts: {4, 5},
        night: rain,
        nightBroken: true,
      );
      expect(aloneAfterDrop.cells, {4});
      expect(aloneAfterDrop.rules, {CampfireRule.wet});
      expect(mistakes([4], conflicts: {}, night: rain).cells, isEmpty);
      expect(mistakes([], conflicts: {4}, night: rain).cells, isEmpty);
    });

    test('name falling and rising wind pairs', () {
      // (0,1)=1 (camp 0) and (2,3)=15 (camp 1) share only a falling diagonal.
      final falling = mistakes(
        [1, 15],
        night: const WindNight(falling: true),
        nightBroken: true,
      );
      expect(falling.cells, {1, 15});
      expect(falling.rules, {CampfireRule.wind});
      expect(
        mistakes([1, 15], night: const WindNight(falling: false)).cells,
        isEmpty,
      );

      // (0,4)=4 (camp 1) and (2,2)=14 (camp 0) share only a rising diagonal.
      final rising = mistakes(
        [4, 14],
        night: const WindNight(falling: false),
        nightBroken: true,
      );
      expect(rising.cells, {4, 14});
      expect(rising.rules, {CampfireRule.wind});
      expect(
        mistakes([4, 14], night: const WindNight(falling: true)).cells,
        isEmpty,
      );
    });

    test('flag a single fire on a smoking square and smoke pairs', () {
      final smoke = SmokeNight([7]);
      final onSmoke = mistakes([7], night: smoke, nightBroken: true);
      expect(onSmoke.cells, {7});
      expect(onSmoke.rules, {CampfireRule.smokeSquare});

      // (0,0)=0 (camp 0) and (2,2)=14 -> use (0,0)=0 and (0,3)=3? Same row.
      // (0,0)=0 (camp 0) and (1,2)=8 (camp 0) share camp.
      // Let's use smoking at (2,2)=14? No, (2,2)=14: neighbors (1,1)=7 (camp 0)
      // and (3,3)=21 (camp 1) -> diff rows, diff cols, diff camps, don't touch!
      final smokeCenter = SmokeNight([14]);
      final pair = mistakes([7, 21], night: smokeCenter, nightBroken: true);
      expect(pair.cells, {7, 21});
      expect(pair.rules, {CampfireRule.smoke});
      // Dropping one leaves the other with no partner.
      expect(
        mistakes([7], conflicts: {7, 21}, night: smokeCenter).cells,
        isEmpty,
      );
    });

    test('name an unsatisfied smoke only once all rows have a fire', () {
      final smoke = SmokeNight([14]);
      // Only 5 rows have fires -> not yet.
      expect(
        mistakes(
          [1, 11, 16, 24, 34],
          conflicts: {},
          night: smoke,
          nightBroken: true,
        ).rules,
        isEmpty,
      );
      // All 6 rows have fires and no wrong fire -> smoke rule named.
      final allRows = mistakes(
        [1, 9, 17, 20, 25, 30],
        conflicts: {},
        night: smoke,
        nightBroken: true,
      );
      expect(allRows.cells, isEmpty);
      expect(allRows.rules, {CampfireRule.smoke});
      // When a wrong fire is present, don't add unsatisfied smoke.
      final withWrongFire = mistakes(
        [0, 5, 9, 17, 20, 25, 30],
        conflicts: {0, 5},
        night: smoke,
        nightBroken: true,
      );
      expect(withWrongFire.cells, {0, 5});
      expect(withWrongFire.rules, {CampfireRule.row});
    });
  });
}
