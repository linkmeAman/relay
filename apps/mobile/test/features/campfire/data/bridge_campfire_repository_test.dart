import 'dart:typed_data';

import 'package:flutter_test/flutter_test.dart';
import 'package:relay/bridge/generated/api/together.dart' as bridge;
import 'package:relay/features/campfire/data/bridge_campfire_repository.dart';
import 'package:relay/features/campfire/data/campfire_bridge_api.dart';
import 'package:relay/features/campfire/domain/campfire_game.dart';

import '../../../support/fake_account_engine.dart';

class _Api implements CampfireBridgeApi {
  final List<String> calls = [];
  List<String> days = const [];

  bridge.CampfireBoard _board(
    String cells, {
    bridge.CampfireNight night = bridge.CampfireNight.clear,
    List<int> nightCells = const [],
    bool nightBroken = false,
  }) => bridge.CampfireBoard(
    puzzleId: 'p-1-6',
    size: 6,
    areas: Uint8List(36),
    cells: cells,
    activeMs: 83500,
    hints: 2,
    solvedAt: 1798720200,
    conflicts: Uint8List.fromList([1, 7]),
    night: night,
    nightCells: Uint8List.fromList(nightCells),
    nightBroken: nightBroken,
  );

  bridge.CampfireNight nextNight = bridge.CampfireNight.clear;
  List<int> nextNightCells = const [];
  bool nextNightBroken = false;

  @override
  Future<bridge.CampfireBoard> open(String puzzleId) async {
    calls.add('open $puzzleId');
    return _board(
      'xf${'.' * 34}',
      night: nextNight,
      nightCells: nextNightCells,
      nightBroken: nextNightBroken,
    );
  }

  @override
  Future<bridge.CampfireBoard> save({
    required String puzzleId,
    required String cells,
    required int activeMs,
  }) async {
    calls.add('save $puzzleId $cells $activeMs');
    return _board(cells);
  }

  @override
  Future<bridge.CampfireBoard> hint({
    required String puzzleId,
    required int activeMs,
  }) async {
    calls.add('hint $puzzleId $activeMs');
    return _board('.' * 36);
  }

  @override
  Future<List<String>> solvedDays({
    required String fromId,
    required String toId,
  }) async {
    calls.add('days $fromId $toId');
    return days;
  }

  @override
  Future<String> shareText(String puzzleId) async => 'share $puzzleId';
}

void main() {
  final api = _Api();
  final repository = BridgeCampfireRepository(FakeAccountEngine(), api: api);
  setUp(api.calls.clear);

  test('a board comes and goes unchanged', () async {
    final game = await repository.open('p-1-6');
    expect(game.cells.take(3), [FireCell.mark, FireCell.fire, FireCell.empty]);
    expect(game.active, const Duration(milliseconds: 83500));
    expect(game.conflicts, {1, 7});
    expect(game.hints, 2);
    expect(game.solvedAt!.toUtc(), DateTime.utc(2026, 12, 31, 12, 30));
    await repository.save('p-1-6', game.cells, const Duration(seconds: 90));
    await repository.hint('p-1-6', const Duration(seconds: 91));
    expect(api.calls, [
      'open p-1-6',
      'save p-1-6 xf${'.' * 34} 90000',
      'hint p-1-6 91000',
    ]);
    expect(await repository.shareText('p-1-6'), 'share p-1-6');
  });

  test('days are local calendar days', () async {
    api.days = ['d-2027-01-02', 'nonsense'];
    final days = await repository.solvedDays(
      DateTime(2026, 12, 28),
      DateTime(2027, 1, 3, 23, 59),
    );
    expect(days, [DateTime(2027, 1, 2)]);
    expect(api.calls, ['days d-2026-12-28 d-2027-01-03']);
    expect(repository.dailyId(DateTime(2027, 2, 3)), 'd-2027-02-03');
  });

  test('maps each night from the bridge', () async {
    api.nextNight = bridge.CampfireNight.clear;
    api.nextNightCells = const [];
    api.nextNightBroken = false;
    var game = await repository.open('d-2026-12-31');
    expect(game.night, isA<ClearNight>());
    expect(game.nightBroken, isFalse);

    api.nextNight = bridge.CampfireNight.rain;
    api.nextNightCells = const [2, 9];
    api.nextNightBroken = true;
    game = await repository.open('d-2026-12-31');
    expect(game.night, isA<RainNight>());
    expect((game.night as RainNight).cells, {2, 9});
    expect(game.nightBroken, isTrue);

    api.nextNight = bridge.CampfireNight.windFalling;
    api.nextNightCells = const [];
    api.nextNightBroken = false;
    game = await repository.open('d-2026-12-31');
    expect(game.night, const WindNight(falling: true));

    api.nextNight = bridge.CampfireNight.windRising;
    game = await repository.open('d-2026-12-31');
    expect(game.night, const WindNight(falling: false));

    api.nextNight = bridge.CampfireNight.smoke;
    api.nextNightCells = const [4, 15];
    api.nextNightBroken = true;
    game = await repository.open('d-2026-12-31');
    expect(game.night, isA<SmokeNight>());
    expect((game.night as SmokeNight).cells, {4, 15});
    expect(game.nightBroken, isTrue);
  });
}
