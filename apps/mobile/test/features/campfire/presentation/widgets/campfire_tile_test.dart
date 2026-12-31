import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:relay/core/errors/relay_failure.dart';

import '../../../../support/campfire_app.dart';

void main() {
  testWidgets('says that the puzzle is ready, and opens it', (tester) async {
    final app = CampfireApp(repository: knownCampfire());
    await app.pump(tester, puzzleId: null);
    expect(find.text('Campfire'), findsOneWidget);
    await tester.tap(find.text("Today's puzzle is ready"));
    await tester.pumpAndSettle();
    expect(app.location, '/campfire/$campfireDailyId');
  });

  testWidgets('two quick taps open the puzzle once', (tester) async {
    final app = CampfireApp(repository: knownCampfire());
    await app.pump(tester, puzzleId: null);
    final tile = find.text("Today's puzzle is ready");
    await tester.tap(tile);
    await tester.tap(tile);
    await tester.pumpAndSettle();
    expect(app.location, '/campfire/$campfireDailyId');
    app.router.pop();
    await tester.pumpAndSettle();
    expect(app.location, '/');
  });

  testWidgets('tells the time in words to a screen reader', (tester) async {
    final handle = tester.ensureSemantics();
    await CampfireApp(repository: knownCampfire(game: solvedCampfireGame()))
        .pump(tester, puzzleId: null);
    expect(find.text('Solved in 3:42'), findsOneWidget);
    expect(
      tester.getSemantics(find.text('Campfire')),
      matchesSemantics(
        label: 'Campfire\nSolved in 3 minutes 42 seconds',
        isButton: true,
        isEnabled: true,
        hasEnabledState: true,
        isFocusable: true,
        hasTapAction: true,
        hasFocusAction: true,
      ),
    );
    handle.dispose();
  });

  testWidgets('stays a way in when the puzzle did not load', (tester) async {
    final app = CampfireApp(repository: knownCampfire())
      ..repository.failure = const RelayFailure(RelayErrorCode.storage);
    await app.pump(tester, puzzleId: null);
    expect(find.text("Today's puzzle"), findsOneWidget);
  });

  testWidgets('opens the new puzzle when the day changed', (tester) async {
    var now = campfireDay;
    final app = CampfireApp(repository: knownCampfire(), clock: () => now);
    await app.pump(tester, puzzleId: null);
    now = DateTime(2027);
    for (final state in [
      AppLifecycleState.inactive,
      AppLifecycleState.resumed,
    ]) {
      tester.binding.handleAppLifecycleStateChanged(state);
    }
    await tester.pumpAndSettle();
    expect(app.repository.opened.last, 'd-2027-01-01');
    await tester.tap(find.text("Today's puzzle is ready"));
    await tester.pumpAndSettle();
    expect(app.location, '/campfire/d-2027-01-01');
  });

  testWidgets('fits half of a small page with large text', (tester) async {
    await CampfireApp(
      repository: knownCampfire(game: campfireGame(marks: [1])),
    ).pump(tester, puzzleId: null, size: const Size(320, 568), textScale: 2);
    expect(find.textContaining('Keep going'), findsOneWidget);
    expect(tester.takeException(), isNull);
  });
}
