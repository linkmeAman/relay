import 'dart:math' as math;

import 'package:flutter/foundation.dart';

/// What the person put on one square.
enum FireCell { empty, mark, fire }

/// Extra rule for a puzzle's night.
sealed class CampfireNight {
  const CampfireNight();
}

class ClearNight extends CampfireNight {
  const ClearNight();

  @override
  bool operator ==(Object other) => other is ClearNight;

  @override
  int get hashCode => (ClearNight).hashCode;
}

class RainNight extends CampfireNight {
  RainNight(Iterable<int> cells) : cells = Set.unmodifiable(cells);

  final Set<int> cells;

  @override
  bool operator ==(Object other) =>
      identical(this, other) ||
      other is RainNight && setEquals(cells, other.cells);

  @override
  int get hashCode => Object.hash(RainNight, Object.hashAllUnordered(cells));
}

class WindNight extends CampfireNight {
  const WindNight({required this.falling});

  /// True from top left to bottom right; false from top right to bottom left.
  final bool falling;

  @override
  bool operator ==(Object other) =>
      identical(this, other) || other is WindNight && falling == other.falling;

  @override
  int get hashCode => Object.hash(WindNight, falling);
}

class SmokeNight extends CampfireNight {
  SmokeNight(Iterable<int> cells) : cells = Set.unmodifiable(cells);

  final Set<int> cells;

  @override
  bool operator ==(Object other) =>
      identical(this, other) ||
      other is SmokeNight && setEquals(cells, other.cells);

  @override
  int get hashCode => Object.hash(SmokeNight, Object.hashAllUnordered(cells));
}

/// One puzzle and how far the person is with it, as the engine tells it.
/// Squares are counted row by row from the top left.
class CampfireGame {
  factory CampfireGame({
    required String puzzleId,
    required int size,
    required List<int> areas,
    required List<FireCell> cells,
    Duration active = Duration.zero,
    int hints = 0,
    DateTime? solvedAt,
    Set<int> conflicts = const {},
    CampfireNight night = const ClearNight(),
    bool nightBroken = false,
  }) {
    assert(areas.length == size * size && cells.length == size * size);
    return CampfireGame._(
      puzzleId: puzzleId,
      size: size,
      areas: List.unmodifiable(areas),
      cells: List.unmodifiable(cells),
      active: active,
      hints: hints,
      solvedAt: solvedAt,
      conflicts: Set.unmodifiable(conflicts),
      night: night,
      nightBroken: nightBroken,
    );
  }

  const CampfireGame._({
    required this.puzzleId,
    required this.size,
    required this.areas,
    required this.cells,
    required this.active,
    required this.hints,
    required this.solvedAt,
    required this.conflicts,
    required this.night,
    required this.nightBroken,
  });

  final String puzzleId;

  /// Squares on one side, and also the number of camps.
  final int size;

  /// The camp of every square, from 0.
  final List<int> areas;
  final List<FireCell> cells;

  /// Time spent with the puzzle in sight.
  final Duration active;
  final int hints;
  final DateTime? solvedAt;

  /// Squares with a fire that breaks a rule.
  final Set<int> conflicts;
  final CampfireNight night;

  /// Whether a rule of the night is broken right now.
  final bool nightBroken;

  bool get isSolved => solvedAt != null;

  /// Whole seconds; a solved puzzle took at least one, as on its card.
  int get seconds => math.max(active.inSeconds, isSolved ? 1 : 0);

  int get filled => cells.where((cell) => cell != FireCell.empty).length;

  /// Nothing was ever done here.
  bool get isUntouched =>
      !isSolved && filled == 0 && hints == 0 && active == Duration.zero;

  /// What is not passed stays the same object, so that a part of the page that
  /// watches one list is not built again for every second of the timer.
  CampfireGame copyWith({
    List<FireCell>? cells,
    Duration? active,
    int? hints,
    Set<int>? conflicts,
    bool? nightBroken,
  }) => CampfireGame._(
    puzzleId: puzzleId,
    size: size,
    areas: areas,
    cells: cells == null ? this.cells : List.unmodifiable(cells),
    active: active ?? this.active,
    hints: hints ?? this.hints,
    solvedAt: solvedAt,
    conflicts: conflicts == null ? this.conflicts : Set.unmodifiable(conflicts),
    night: night,
    nightBroken: nightBroken ?? this.nightBroken,
  );
}

/// What a hint did to the board.
sealed class CampfireHint {
  const CampfireHint(this.cell);

  final int cell;

  /// The hint that led from [before] to [after]; null when no fire changed.
  static CampfireHint? between(List<FireCell> before, List<FireCell> after) {
    for (var cell = 0; cell < after.length; cell++) {
      final was = before[cell] == FireCell.fire;
      final now = after[cell] == FireCell.fire;
      if (was != now) return now ? PlaceFire(cell) : RemoveFire(cell);
    }
    return null;
  }
}

class PlaceFire extends CampfireHint {
  const PlaceFire(super.cell);
}

class RemoveFire extends CampfireHint {
  const RemoveFire(super.cell);
}
