import 'campfire_game.dart';

/// The rules a fire or pair of fires can break.
enum CampfireRule { row, column, camp, touch, wet, wind, smokeSquare, smoke }

/// What to tell about the fires that the engine found wrong, or an unsatisfied
/// smoke once every row has a fire.
///
/// Only the engine decides that something is wrong (UIA-017); this names the
/// rule for the words under the board. A fire taken away since the engine
/// looked is left out, and so is one that is alone without a single-square
/// night rule.
({Set<int> cells, Set<CampfireRule> rules}) campfireMistakes({
  required int size,
  required List<int> areas,
  required List<FireCell> board,
  required Set<int> conflicts,
  CampfireNight night = const ClearNight(),
  bool nightBroken = false,
}) {
  final fires = [
    for (final cell in conflicts)
      if (board[cell] == FireCell.fire) cell,
  ];
  final cells = <int>{};
  final rules = <CampfireRule>{};
  for (final fire in fires) {
    switch (night) {
      case RainNight(cells: final wet) when wet.contains(fire):
        cells.add(fire);
        rules.add(CampfireRule.wet);
      case SmokeNight(cells: final smoking) when smoking.contains(fire):
        cells.add(fire);
        rules.add(CampfireRule.smokeSquare);
      default:
        break;
    }
    for (final other in fires) {
      if (other <= fire) continue;
      final broken = _brokenBy(size, areas, night, fire, other);
      if (broken.isEmpty) continue;
      cells.addAll([fire, other]);
      rules.addAll(broken);
    }
  }
  if (cells.isEmpty &&
      nightBroken &&
      night is SmokeNight &&
      _allRowsHaveFire(size, board)) {
    rules.add(CampfireRule.smoke);
  }
  return (cells: cells, rules: rules);
}

Set<CampfireRule> _brokenBy(
  int size,
  List<int> areas,
  CampfireNight night,
  int a,
  int b,
) {
  final ar = a ~/ size;
  final ac = a % size;
  final br = b ~/ size;
  final bc = b % size;
  final rows = (ar - br).abs();
  final columns = (ac - bc).abs();
  return {
    if (rows == 0) CampfireRule.row,
    if (columns == 0) CampfireRule.column,
    if (areas[a] == areas[b]) CampfireRule.camp,
    if (rows <= 1 && columns <= 1) CampfireRule.touch,
    if (night case WindNight(:final falling)
        when falling ? ar + bc == br + ac : ar + ac == br + bc)
      CampfireRule.wind,
    if (night case SmokeNight(cells: final smoking)
        when smoking.any((s) => _adjacent(size, a, s) && _adjacent(size, b, s)))
      CampfireRule.smoke,
  };
}

bool _adjacent(int size, int cell, int target) {
  if (cell == target) return false;
  return (cell ~/ size - target ~/ size).abs() <= 1 &&
      (cell % size - target % size).abs() <= 1;
}

bool _allRowsHaveFire(int size, List<FireCell> board) {
  for (var row = 0; row < size; row++) {
    final start = row * size;
    var found = false;
    for (var col = 0; col < size; col++) {
      if (board[start + col] == FireCell.fire) {
        found = true;
        break;
      }
    }
    if (!found) return false;
  }
  return true;
}
