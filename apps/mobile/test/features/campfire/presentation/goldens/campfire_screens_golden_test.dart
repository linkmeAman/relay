import 'package:flutter_test/flutter_test.dart';
import 'package:relay/features/campfire/domain/campfire_game.dart';

import '../../../../support/campfire_app.dart';
import '../../../../support/screen_goldens.dart';

ScreenScene _scene({
  CampfireGame? game,
  String puzzleId = campfireDailyId,
  bool known = true,
  Object? failure,
  Future<void> Function(WidgetTester tester)? arrange,
  List<ScreenView> views = const [ScreenView.phone],
}) => ScreenScene(
  location: '/campfire/$puzzleId',
  arrange: arrange,
  views: views,
  overrides: () => campfireOverrides(
    (known ? knownCampfire(game: game) : FakeCampfireRepository())
      ..failure = failure,
    picker: FakeCampfireChatPicker(),
    // The timer stands still in a picture.
    elapsed: () => Duration.zero,
  ),
);

Future<void> _tap(WidgetTester tester, Finder finder) async {
  await tester.ensureVisible(finder);
  await tester.tap(finder);
}

void main() {
  final solution = solutionOf(7);
  screenGoldens({
    'campfire_board': _scene(
      game: campfireGame(
        fires: solution.take(3),
        marks: [1, 2, 7, 8, 24, 30, 40],
        active: const Duration(seconds: 84),
      ),
      views: criticalViews,
    ),
    'campfire_night_clear': _scene(
      game: campfireGame(
        night: const ClearNight(),
        fires: solution.take(2),
        marks: [1, 8, 24],
        active: const Duration(seconds: 84),
      ),
      views: const [ScreenView.phone, ScreenView.small],
    ),
    'campfire_night_rain': _scene(
      game: campfireGame(
        night: RainNight([10, 18, 32, 44]),
        fires: solution.take(2),
        marks: [1, 10, 24],
        active: const Duration(seconds: 84),
      ),
      views: criticalViews,
    ),
    'campfire_night_wind': _scene(
      game: campfireGame(
        night: const WindNight(falling: true),
        fires: solution.take(2),
        marks: [1, 8, 24],
        active: const Duration(seconds: 84),
      ),
      views: const [ScreenView.phone, ScreenView.small],
    ),
    'campfire_night_smoke': _scene(
      game: campfireGame(
        night: SmokeNight([10, 32]),
        fires: solution.take(2),
        marks: [10, 24],
        active: const Duration(seconds: 84),
      ),
      views: criticalViews,
    ),
    'campfire_mistake': _scene(
      game: campfireGame(marks: [20], active: const Duration(seconds: 84)),
      arrange: (tester) async {
        await tester.longPress(campfireSquare(0));
        await tester.longPress(campfireSquare(8));
      },
    ),
    'campfire_hint': _scene(
      arrange: (tester) => _tap(tester, find.text('Hint')),
    ),
    'campfire_large_board': _scene(
      puzzleId: 'p-48213-8',
      views: const [ScreenView.phone, ScreenView.small],
    ),
    'campfire_help': _scene(known: false, views: criticalViews),
    'campfire_solved': _scene(game: solvedCampfireGame(), views: criticalViews),
    'campfire_practice': _scene(
      game: solvedCampfireGame(),
      arrange: (tester) => _tap(tester, find.text('Play another one')),
    ),
    'campfire_share': _scene(
      game: solvedCampfireGame(),
      arrange: (tester) => _tap(tester, find.text('Share in a chat')),
    ),
    'campfire_error': _scene(failure: StateError('storage')),
  });
}
