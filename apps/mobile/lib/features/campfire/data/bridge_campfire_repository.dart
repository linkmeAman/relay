import '../../../bridge/generated/api/together.dart' as bridge;
import '../../../services/engine/account_engine.dart';
import '../domain/campfire_game.dart';
import '../domain/campfire_puzzle.dart';
import 'campfire_bridge_api.dart';
import 'campfire_repository.dart';

/// Bridge-backed [CampfireRepository] (UIA-015, UIA-018, ADR-076).
///
/// Games lie in the chat's encrypted store, so every call goes through the
/// account's [AccountEngine], which configures the engine, maps errors and
/// drops what arrives after the account has ended.
class BridgeCampfireRepository implements CampfireRepository {
  const BridgeCampfireRepository(
    this._engine, {
    this._api = const FrbCampfireBridgeApi(),
  });

  final AccountEngine _engine;
  final CampfireBridgeApi _api;

  @override
  Future<CampfireGame> open(String puzzleId) async =>
      mapCampfireGame(await _engine.runForAccount(() => _api.open(puzzleId)));

  @override
  Future<CampfireGame> save(
    String puzzleId,
    List<FireCell> cells,
    Duration active,
  ) async => mapCampfireGame(
    await _engine.runForAccount(
      () => _api.save(
        puzzleId: puzzleId,
        cells: cells.map(campfireCellLetter).join(),
        activeMs: active.inMilliseconds,
      ),
    ),
  );

  @override
  Future<CampfireGame> hint(String puzzleId, Duration active) async =>
      mapCampfireGame(
        await _engine.runForAccount(
          () => _api.hint(puzzleId: puzzleId, activeMs: active.inMilliseconds),
        ),
      );

  @override
  Future<List<DateTime>> solvedDays(DateTime from, DateTime to) async {
    final ids = await _engine.runForAccount(
      () => _api.solvedDays(fromId: dailyId(from), toId: dailyId(to)),
    );
    return [
      for (final id in ids)
        if (CampfirePuzzle.parse(id) case DailyCampfire(:final day)) day,
    ];
  }

  @override
  Future<String> shareText(String puzzleId) =>
      _engine.runForAccount(() => _api.shareText(puzzleId));

  @override
  String dailyId(DateTime day) => campfireDailyId(day);

  static String campfireDailyId(DateTime day) {
    String digits(int number, int width) => '$number'.padLeft(width, '0');
    final local = day.toLocal();
    return 'd-${digits(local.year, 4)}-${digits(local.month, 2)}-'
        '${digits(local.day, 2)}';
  }

  static String campfireCellLetter(FireCell cell) => switch (cell) {
    FireCell.empty => '.',
    FireCell.mark => 'x',
    FireCell.fire => 'f',
  };

  static CampfireGame mapCampfireGame(bridge.CampfireBoard board) =>
      CampfireGame(
        puzzleId: board.puzzleId,
        size: board.size,
        areas: board.areas,
        cells: [
          for (final letter in board.cells.split(''))
            switch (letter) {
              'x' => FireCell.mark,
              'f' => FireCell.fire,
              _ => FireCell.empty,
            },
        ],
        active: Duration(milliseconds: board.activeMs.toInt()),
        hints: board.hints,
        solvedAt: switch (board.solvedAt) {
          final at? => DateTime.fromMillisecondsSinceEpoch(at.toInt() * 1000),
          null => null,
        },
        conflicts: board.conflicts.toSet(),
        night: switch (board.night) {
          bridge.CampfireNight.clear => const ClearNight(),
          bridge.CampfireNight.rain => RainNight(board.nightCells),
          bridge.CampfireNight.windFalling => const WindNight(falling: true),
          bridge.CampfireNight.windRising => const WindNight(falling: false),
          bridge.CampfireNight.smoke => SmokeNight(board.nightCells),
        },
        nightBroken: board.nightBroken,
      );
}
