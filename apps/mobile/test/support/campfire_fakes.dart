import 'dart:async';

import 'package:flutter_riverpod/misc.dart';
import 'package:relay/core/errors/relay_failure.dart';
import 'package:relay/features/campfire/application/campfire_providers.dart';
import 'package:relay/features/campfire/application/campfire_share.dart';
import 'package:relay/features/campfire/data/campfire_repository.dart';
import 'package:relay/features/campfire/domain/campfire_game.dart';
import 'package:relay/features/campfire/domain/campfire_puzzle.dart';

/// The day of every Campfire test, a Thursday with a board of seven.
final campfireDay = DateTime(2026, 12, 31, 18);
const campfireDailyId = 'd-2026-12-31';

/// One column for the fire of every row, touching none.
const Map<int, List<int>> _columns = {
  6: [1, 3, 5, 0, 2, 4],
  7: [0, 2, 4, 6, 1, 3, 5],
  8: [1, 3, 5, 7, 0, 2, 4, 6],
};

/// The squares with a fire in the solved board, row by row.
List<int> solutionOf(int size) => [
  for (final (row, column) in _columns[size]!.indexed) row * size + column,
];

/// Every square belongs to the camp of the fire it can be reached from first,
/// so each camp is in one piece.
List<int> areasOf(int size) {
  final areas = List.filled(size * size, -1);
  var edge = solutionOf(size);
  for (final (camp, cell) in edge.indexed) {
    areas[cell] = camp;
  }
  while (edge.isNotEmpty) {
    final next = <int>[];
    for (final cell in edge) {
      for (final other in [
        if (cell % size > 0) cell - 1,
        if (cell % size < size - 1) cell + 1,
        cell - size,
        cell + size,
      ]) {
        if (other < 0 || other >= areas.length || areas[other] >= 0) continue;
        areas[other] = areas[cell];
        next.add(other);
      }
    }
    edge = next;
  }
  return areas;
}

List<FireCell> campfireCells(
  int size, {
  Iterable<int> fires = const [],
  Iterable<int> marks = const [],
}) => [
  for (var cell = 0; cell < size * size; cell++)
    fires.contains(cell)
        ? FireCell.fire
        : marks.contains(cell)
        ? FireCell.mark
        : FireCell.empty,
];

CampfireGame campfireGame({
  String puzzleId = campfireDailyId,
  int size = 7,
  Iterable<int> fires = const [],
  Iterable<int> marks = const [],
  Duration active = Duration.zero,
  int hints = 0,
  DateTime? solvedAt,
  Set<int> conflicts = const {},
  CampfireNight night = const ClearNight(),
  bool nightBroken = false,
}) => CampfireGame(
  puzzleId: puzzleId,
  size: size,
  areas: areasOf(size),
  cells: campfireCells(size, fires: fires, marks: marks),
  active: active,
  hints: hints,
  solvedAt: solvedAt,
  conflicts: conflicts,
  night: night,
  nightBroken: nightBroken,
);

CampfireGame solvedCampfireGame({
  String puzzleId = campfireDailyId,
  int size = 7,
  Duration active = const Duration(minutes: 3, seconds: 42),
  int hints = 0,
  CampfireNight night = const ClearNight(),
}) => campfireGame(
  puzzleId: puzzleId,
  size: size,
  fires: solutionOf(size),
  active: active,
  hints: hints,
  solvedAt: campfireDay,
  night: night,
);

/// An engine in memory, with the rules of the real one.
class FakeCampfireRepository implements CampfireRepository {
  final Map<String, CampfireGame> games = {};
  final Map<String, CampfireNight> nights = {};
  List<DateTime> solved = [];

  /// Thrown by every call while set.
  Object? failure;

  /// Every call waits for it while set.
  Completer<void>? gate;

  /// Only [solvedDays] waits for it while set.
  Completer<void>? daysGate;

  final List<String> opened = [];
  final List<({List<FireCell> cells, Duration active})> saves = [];
  int hintCalls = 0;

  Future<void> _answer() async {
    await gate?.future;
    if (failure case final failure?) throw failure;
  }

  @override
  Future<CampfireGame> open(String puzzleId) async {
    opened.add(puzzleId);
    await _answer();
    final size = switch (CampfirePuzzle.parse(puzzleId)) {
      PracticeCampfire(:final size) => size,
      DailyCampfire(:final day) => switch (day.weekday) {
        <= DateTime.wednesday => 6,
        DateTime.sunday => 8,
        _ => 7,
      },
      null => throw const RelayFailure(RelayErrorCode.invalidInput),
    };
    return games[puzzleId] ??
        campfireGame(
          puzzleId: puzzleId,
          size: size,
          night: nights[puzzleId] ?? const ClearNight(),
        );
  }

  @override
  Future<CampfireGame> save(
    String puzzleId,
    List<FireCell> cells,
    Duration active,
  ) async {
    saves.add((cells: cells, active: active));
    await _answer();
    return _keep(puzzleId, cells, active, null);
  }

  @override
  Future<CampfireGame> hint(String puzzleId, Duration active) async {
    hintCalls += 1;
    await _answer();
    final before = games[puzzleId] ?? await open(puzzleId);
    final solution = solutionOf(before.size);
    final cells = [...before.cells];
    final wrong = [
      for (final (cell, value) in cells.indexed)
        if (value == FireCell.fire && !solution.contains(cell)) cell,
    ];
    if (wrong.isNotEmpty) {
      cells[wrong.first] = FireCell.empty;
    } else {
      cells[solution.firstWhere((cell) => cells[cell] != FireCell.fire)] =
          FireCell.fire;
    }
    return _keep(puzzleId, cells, active, before.hints + 1);
  }

  Future<CampfireGame> _keep(
    String puzzleId,
    List<FireCell> cells,
    Duration active,
    int? hints,
  ) async {
    final before = games[puzzleId] ?? await open(puzzleId);
    if (before.isSolved) return before;
    final size = before.size;
    final fires = [
      for (final (cell, value) in cells.indexed)
        if (value == FireCell.fire) cell,
    ];
    final conflicts = <int>{};
    var nightBroken = false;
    for (final a in fires) {
      for (final b in fires) {
        if (a == b) continue;
        final onWind = _onWind(size, before.night, a, b);
        if (onWind) nightBroken = true;
        if (onWind || _clash(before, a, b)) conflicts.add(a);
      }
    }
    var smokesOk = true;
    switch (before.night) {
      case ClearNight() || WindNight():
        break;
      case RainNight(cells: final wet):
        for (final fire in fires) {
          if (wet.contains(fire)) {
            conflicts.add(fire);
            nightBroken = true;
          }
        }
      case SmokeNight(cells: final smoking):
        for (final s in smoking) {
          if (fires.contains(s)) {
            conflicts.add(s);
            nightBroken = true;
          }
          final around = [
            for (final f in fires)
              if (f != s &&
                  (f ~/ size - s ~/ size).abs() <= 1 &&
                  (f % size - s % size).abs() <= 1)
                f,
          ];
          if (around.length >= 2) {
            nightBroken = true;
            conflicts.addAll(around);
          }
          if (around.length != 1) smokesOk = false;
        }
        if (!smokesOk && _allRowsHaveFire(size, cells)) nightBroken = true;
    }
    return games[puzzleId] = CampfireGame(
      puzzleId: puzzleId,
      size: size,
      areas: before.areas,
      cells: cells,
      active: active,
      hints: hints ?? before.hints,
      solvedAt: fires.length == size && conflicts.isEmpty && smokesOk
          ? campfireDay
          : null,
      conflicts: conflicts,
      night: before.night,
      nightBroken: nightBroken,
    );
  }

  static bool _onWind(int size, CampfireNight night, int a, int b) =>
      switch (night) {
        WindNight(:final falling) =>
          falling
              ? a ~/ size + b % size == b ~/ size + a % size
              : a ~/ size + a % size == b ~/ size + b % size,
        _ => false,
      };

  static bool _allRowsHaveFire(int size, List<FireCell> cells) {
    for (var row = 0; row < size; row++) {
      final start = row * size;
      if (!cells.sublist(start, start + size).contains(FireCell.fire)) {
        return false;
      }
    }
    return true;
  }

  static bool _clash(CampfireGame game, int a, int b) {
    final rows = (a ~/ game.size - b ~/ game.size).abs();
    final columns = (a % game.size - b % game.size).abs();
    return rows == 0 ||
        columns == 0 ||
        game.areas[a] == game.areas[b] ||
        (rows <= 1 && columns <= 1);
  }

  @override
  Future<List<DateTime>> solvedDays(DateTime from, DateTime to) async {
    await daysGate?.future;
    await _answer();
    return [
      for (final day in solved)
        if (!day.isBefore(DateTime(from.year, from.month, from.day)) &&
            !day.isAfter(to))
          day,
    ];
  }

  @override
  Future<String> shareText(String puzzleId) async => 'Campfire $puzzleId';

  @override
  String dailyId(DateTime day) {
    String two(int value) => value.toString().padLeft(2, '0');
    return 'd-${day.year}-${two(day.month)}-${two(day.day)}';
  }
}

class FakeCampfireChatPicker implements CampfireChatPicker {
  List<CampfireChat> list = [
    (id: 'c-1', name: '@sam'),
    (id: 'c-2', name: '@river'),
  ];
  Object? listFailure;
  Object? sendFailure;
  Completer<void>? sendGate;
  final List<(String, String)> shared = [];

  @override
  Future<List<CampfireChat>> chats() async {
    if (listFailure case final failure?) throw failure;
    return list;
  }

  @override
  Future<void> share(String chatId, String puzzleId) async {
    if (sendFailure case final failure?) throw failure;
    shared.add((chatId, puzzleId));
    if (sendGate case final gate?) await gate.future;
  }
}

/// What the Campfire pages need. [elapsed] drives the timer.
List<Override> campfireOverrides(
  FakeCampfireRepository repository, {
  CampfireChatPicker? picker,
  DateTime Function()? clock,
  Duration Function()? elapsed,
}) => [
  campfireRepositoryProvider.overrideWithValue(repository),
  campfireChatPickerProvider.overrideWithValue(picker),
  campfireClockProvider.overrideWithValue(clock ?? () => campfireDay),
  if (elapsed != null) campfireElapsedProvider.overrideWithValue(elapsed),
];
