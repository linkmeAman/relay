import '../../../bridge/generated/api/together.dart' as bridge;

/// Seam over the generated Campfire calls, so the repository can be tested
/// without `RustLib` (UIA-015).
abstract class CampfireBridgeApi {
  Future<bridge.CampfireBoard> open(String puzzleId);

  Future<bridge.CampfireBoard> save({
    required String puzzleId,
    required String cells,
    required int activeMs,
  });

  Future<bridge.CampfireBoard> hint({
    required String puzzleId,
    required int activeMs,
  });

  Future<List<String>> solvedDays({
    required String fromId,
    required String toId,
  });

  Future<String> shareText(String puzzleId);
}

class FrbCampfireBridgeApi implements CampfireBridgeApi {
  const FrbCampfireBridgeApi();

  @override
  Future<bridge.CampfireBoard> open(String puzzleId) =>
      bridge.campfireOpen(puzzleId: puzzleId);

  @override
  Future<bridge.CampfireBoard> save({
    required String puzzleId,
    required String cells,
    required int activeMs,
  }) =>
      bridge.campfireSave(puzzleId: puzzleId, cells: cells, activeMs: activeMs);

  @override
  Future<bridge.CampfireBoard> hint({
    required String puzzleId,
    required int activeMs,
  }) => bridge.campfireHint(puzzleId: puzzleId, activeMs: activeMs);

  @override
  Future<List<String>> solvedDays({
    required String fromId,
    required String toId,
  }) => bridge.campfireSolvedDays(fromId: fromId, toId: toId);

  @override
  Future<String> shareText(String puzzleId) =>
      bridge.campfireShareText(puzzleId: puzzleId);
}
