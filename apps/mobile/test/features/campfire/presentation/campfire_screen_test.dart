import 'dart:async';
import 'dart:math' as math;

import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:relay/core/errors/relay_failure.dart';
import 'package:relay/features/campfire/domain/campfire_game.dart';
import 'package:relay/features/campfire/presentation/widgets/campfire_board.dart';
import 'package:relay/features/campfire/presentation/widgets/campfire_night_strip.dart';

import '../../../support/campfire_app.dart';

FireCell _cell(WidgetTester tester, int cell) =>
    tester.widget<CampfireBoard>(find.byType(CampfireBoard)).cells[cell];

Future<void> _tap(WidgetTester tester, int cell) async {
  await tester.tap(campfireSquare(cell));
  await tester.pump();
  await tester.pump();
}

/// What the timer shows.
int _seconds(WidgetTester tester) {
  final shown = tester
      .widgetList<Text>(find.byType(Text))
      .map((text) => RegExp(r'^(\d+):(\d\d)$').firstMatch(text.data ?? ''))
      .nonNulls
      .single;
  return int.parse(shown[1]!) * 60 + int.parse(shown[2]!);
}

/// Pages and sheets that slide take about this long, in sight.
Matcher _justAfter(int seconds) => inInclusiveRange(seconds, seconds + 1);

void main() {
  group('the page', () {
    testWidgets('loads, and shows which puzzle it is', (tester) async {
      final app = CampfireApp(repository: knownCampfire());
      await app.pump(tester, puzzleId: null);
      app.repository.gate = Completer<void>();
      app.router.push('/campfire/$campfireDailyId').ignore();
      await tester.pump();
      await tester.pump(const Duration(seconds: 1));
      expect(find.text('Loading the puzzle…'), findsOneWidget);
      app.repository.gate!.complete();
      await tester.pumpAndSettle();
      expect(find.text('Campfire'), findsOneWidget);
      expect(find.text("Today's puzzle · 7 camps"), findsOneWidget);
      expect(find.text('0:00'), findsOneWidget);
      expect(find.textContaining('One fire in each row'), findsOneWidget);
      for (final action in ['Undo', 'Hint', 'Clear']) {
        expect(find.text(action), findsOneWidget);
      }
    });

    testWidgets('names an older day and a practice puzzle', (tester) async {
      final app = CampfireApp(repository: knownCampfire());
      await app.pump(tester, puzzleId: 'd-2026-12-29');
      expect(find.text('December 29 · 6 camps'), findsOneWidget);
      app.router.pushReplacement('/campfire/p-48213-8').ignore();
      await tester.pumpAndSettle();
      expect(find.text('Practice · 8 camps'), findsOneWidget);
    });

    testWidgets('says that it did not open, and tries again', (tester) async {
      final app = CampfireApp(repository: knownCampfire())
        ..repository.failure = const RelayFailure(RelayErrorCode.storage);
      await app.pump(tester);
      expect(find.text("This puzzle didn't open"), findsOneWidget);
      app.repository.failure = null;
      await tester.tap(find.text('Retry'));
      await tester.pumpAndSettle();
      expect(find.byType(CampfireBoard), findsOneWidget);
    });

    testWidgets('offers no retry for a puzzle that does not exist', (
      tester,
    ) async {
      await CampfireApp(repository: knownCampfire())
          .pump(tester, puzzleId: 'nonsense');
      expect(find.text("This puzzle didn't open"), findsOneWidget);
      expect(find.text('Retry'), findsNothing);
    });

    testWidgets('keeps the puzzle that was open at midnight', (tester) async {
      var now = DateTime(2026, 12, 31, 23, 59);
      final app = CampfireApp(repository: knownCampfire(), clock: () => now);
      await app.pump(tester);
      now = DateTime(2027, 1, 1, 0, 1);
      await tester.pump(const Duration(minutes: 2));
      await _tap(tester, 1);
      expect(find.text("Today's puzzle · 7 camps"), findsOneWidget);
      expect(app.repository.games.keys, [campfireDailyId]);
    });
  });

  group('the board', () {
    testWidgets('changes with taps and with a long press', (tester) async {
      final app = CampfireApp(repository: knownCampfire());
      await app.pump(tester);
      await _tap(tester, 10);
      expect(_cell(tester, 10), FireCell.mark);
      await _tap(tester, 10);
      expect(_cell(tester, 10), FireCell.fire);
      await _tap(tester, 10);
      expect(_cell(tester, 10), FireCell.empty);
      await tester.longPress(campfireSquare(24));
      await tester.pump();
      expect(_cell(tester, 24), FireCell.fire);
      expect(app.repository.games[campfireDailyId]!.cells[24], FireCell.fire);
    });

    testWidgets('marks a wrong pair and says which rule', (tester) async {
      await CampfireApp(repository: knownCampfire()).pump(tester);
      final board = find.byType(CampfireBoard);
      final before = tester.getTopLeft(board);
      await tester.longPress(campfireSquare(0));
      await tester.longPress(campfireSquare(6));
      await tester.pumpAndSettle();
      expect(find.textContaining('in the same row.'), findsOneWidget);
      expect(
        find.descendant(of: board, matching: find.byIcon(Icons.error_rounded)),
        findsNWidgets(2),
      );
      expect(tester.getTopLeft(board), before, reason: 'it never moves');
      await _tap(tester, 6);
      expect(find.textContaining('One fire in each row'), findsOneWidget);
      expect(
        find.descendant(of: board, matching: find.byIcon(Icons.error_rounded)),
        findsNothing,
      );
    });

    testWidgets('can be used with the keyboard alone', (tester) async {
      await CampfireApp(repository: knownCampfire()).pump(tester);
      final board = find.byType(CampfireBoard);
      Focus.of(tester.element(campfireSquare(0))).requestFocus();
      await tester.pump();
      Future<void> press(LogicalKeyboardKey key) async {
        await tester.sendKeyEvent(key);
        await tester.pump();
      }

      await press(LogicalKeyboardKey.arrowRight);
      await press(LogicalKeyboardKey.arrowDown);
      await press(LogicalKeyboardKey.keyF);
      expect(_cell(tester, 8), FireCell.fire);
      await press(LogicalKeyboardKey.arrowLeft);
      await press(LogicalKeyboardKey.space);
      expect(_cell(tester, 7), FireCell.mark);
      await press(LogicalKeyboardKey.enter);
      expect(_cell(tester, 7), FireCell.fire);
      // The board is one stop: Tab leaves it for the actions.
      await press(LogicalKeyboardKey.tab);
      expect(
        find.ancestor(
          of: find.byWidget(primaryFocus!.context!.widget),
          matching: board,
        ),
        findsNothing,
      );
      await press(LogicalKeyboardKey.enter);
      expect(_cell(tester, 7), FireCell.mark, reason: 'Undo is next');
    });

    testWidgets('reads as rows and columns to a screen reader', (tester) async {
      final handle = tester.ensureSemantics();
      await CampfireApp(
        repository: knownCampfire(
          game: campfireGame(marks: [1], fires: [9]),
        ),
      ).pump(tester);
      final camp = areasOf(7)[9] + 1;
      expect(
        tester.getSemantics(campfireSquare(9)),
        matchesSemantics(
          label: 'Row 2, column 3, camp $camp',
          value: 'Fire',
          isButton: true,
          hasTapAction: true,
          hasLongPressAction: true,
          onTapHint: 'change it',
          onLongPressHint: 'set a fire',
        ),
      );
      expect(tester.getSemantics(campfireSquare(1)).value, 'Cross');
      expect(tester.getSemantics(campfireSquare(2)).value, 'Empty');
      expect(find.bySemanticsLabel('Time: 0 seconds'), findsOneWidget);
      await tester.longPress(campfireSquare(13));
      await tester.pumpAndSettle();
      expect(
        tester.getSemantics(campfireSquare(13)).value,
        'Fire, breaks a rule',
      );
      handle.dispose();
    });

    testWidgets('is not mirrored for a right-to-left language', (tester) async {
      await CampfireApp(repository: knownCampfire())
          .pump(tester, direction: TextDirection.rtl);
      expect(
        tester.getCenter(campfireSquare(0)).dx,
        lessThan(tester.getCenter(campfireSquare(6)).dx),
      );
      expect(tester.takeException(), isNull);
    });
  });

  group('the timer', () {
    testWidgets('stands under a sheet and with the app away', (tester) async {
      final app = CampfireApp(repository: knownCampfire());
      await app.pump(tester);
      await tester.pump(const Duration(seconds: 3));
      await tester.pump();
      final before = _seconds(tester);
      expect(before, _justAfter(3));

      await tester.tap(find.byTooltip('How to play'));
      await tester.pumpAndSettle();
      await tester.pump(const Duration(minutes: 1));
      await tester.tap(find.text('Got it'));
      await tester.pumpAndSettle();
      final after = _seconds(tester);
      expect(after, _justAfter(before), reason: 'not the minute of the sheet');

      for (final state in [
        AppLifecycleState.inactive,
        AppLifecycleState.hidden,
        AppLifecycleState.paused,
      ]) {
        tester.binding.handleAppLifecycleStateChanged(state);
      }
      await tester.pump(const Duration(minutes: 1));
      expect(
        app.repository.games[campfireDailyId]!.active.inSeconds,
        after,
        reason: 'kept when the app goes away',
      );
      for (final state in [
        AppLifecycleState.hidden,
        AppLifecycleState.inactive,
        AppLifecycleState.resumed,
      ]) {
        tester.binding.handleAppLifecycleStateChanged(state);
      }
      await tester.pump(const Duration(seconds: 2));
      await tester.pump();
      expect(_seconds(tester), _justAfter(after + 2));
    });

    testWidgets('goes on after leaving and coming back', (tester) async {
      final app = CampfireApp(repository: knownCampfire());
      await app.pump(tester);
      await _tap(tester, 1);
      await tester.pump(const Duration(seconds: 84));
      await tester.pageBack();
      await tester.pumpAndSettle();
      expect(find.text('Keep going, 1:24'), findsOneWidget);
      await tester.tap(find.text('Keep going, 1:24'));
      await tester.pumpAndSettle();
      expect(app.location, '/campfire/$campfireDailyId');
      expect(_seconds(tester), _justAfter(84));
      expect(_cell(tester, 1), FireCell.mark);
    });
  });

  group('the actions', () {
    testWidgets('Clear empties a few squares at once', (tester) async {
      await CampfireApp(repository: knownCampfire()).pump(tester);
      for (final cell in [1, 2, 3]) {
        await _tap(tester, cell);
      }
      await tester.tap(find.text('Clear'));
      await tester.pumpAndSettle();
      expect(find.text('Clear the board?'), findsNothing);
      expect(_cell(tester, 1), FireCell.empty);
    });

    testWidgets('Clear asks for more, and Undo brings them back', (
      tester,
    ) async {
      await CampfireApp(repository: knownCampfire()).pump(tester);
      for (final cell in [1, 2, 3, 4]) {
        await _tap(tester, cell);
      }
      await tester.tap(find.text('Clear'));
      await tester.pumpAndSettle();
      await tester.tap(find.text('Cancel'));
      await tester.pumpAndSettle();
      expect(_cell(tester, 4), FireCell.mark);

      await tester.tap(find.text('Clear'));
      await tester.pumpAndSettle();
      await tester.tap(find.text('Clear').last);
      await tester.pumpAndSettle();
      expect(_cell(tester, 4), FireCell.empty);

      await tester.tap(find.text('Undo'));
      await tester.pumpAndSettle();
      expect(_cell(tester, 4), FireCell.mark);
    });

    testWidgets('Hint sets a fire and says where', (tester) async {
      await CampfireApp(repository: knownCampfire()).pump(tester);
      await tester.tap(find.text('Hint'));
      await tester.pumpAndSettle();
      expect(_cell(tester, 0), FireCell.fire);
      expect(
        find.text('Hint: a fire goes in row 1, column 1.'),
        findsOneWidget,
      );
    });

    testWidgets('a failed save has a Retry', (tester) async {
      final app = CampfireApp(repository: knownCampfire());
      await app.pump(tester);
      app.repository.failure = const RelayFailure(RelayErrorCode.storage);
      await _tap(tester, 1);
      expect(find.text("Your last change isn't saved."), findsOneWidget);
      app.repository.failure = null;
      await tester.tap(find.text('Retry'));
      await tester.pumpAndSettle();
      expect(find.text("Your last change isn't saved."), findsNothing);
      expect(app.repository.games[campfireDailyId]!.filled, 1);
    });
  });

  group('How to play', () {
    testWidgets('opens on the first visit only', (tester) async {
      final app = CampfireApp();
      await app.pump(tester);
      expect(find.text('Got it'), findsOneWidget);
      expect(
        find.bySemanticsLabel(RegExp('Example: a board with four camps')),
        findsOneWidget,
      );
      await tester.tap(find.text('Got it'));
      await tester.pumpAndSettle();
      app.router.pushReplacement('/campfire/p-5-6').ignore();
      await tester.pumpAndSettle();
      expect(find.text('Got it'), findsNothing);
      await tester.tap(find.byTooltip('How to play'));
      await tester.pumpAndSettle();
      expect(find.text('Got it'), findsOneWidget);
    });
  });

  testWidgets('How to play waits while another page lies over the puzzle', (
    tester,
  ) async {
    final app = CampfireApp();
    final gate = app.repository.daysGate = Completer<void>();
    await app.pump(tester);
    app.router.push('/').ignore();
    await tester.pumpAndSettle();
    gate.complete();
    await tester.pumpAndSettle();
    expect(find.text('Got it'), findsNothing);
    app.router.pop();
    await tester.pumpAndSettle();
    expect(find.text('Got it'), findsOneWidget);
    await tester.tap(find.text('Got it'));
    await tester.pumpAndSettle();
    expect(find.text('Got it'), findsNothing);
  });

  group('solved', () {
    testWidgets('comes with the last fire', (tester) async {
      final app = CampfireApp(repository: knownCampfire())
        ..repository.solved.add(DateTime(2026, 12, 31));
      await app.pump(tester);
      await tester.pump(const Duration(seconds: 62));
      for (final cell in solutionOf(7)) {
        await tester.longPress(campfireSquare(cell));
      }
      await tester.pumpAndSettle();
      expect(find.text('Solved!'), findsOneWidget);
      expect(find.byType(CampfireBoard), findsNothing);
      expect(find.text('no hints'), findsOneWidget);
      expect(find.text('3 days this week'), findsOneWidget);
      expect(
        find.bySemanticsLabel('3 days this week: Monday, Wednesday, Thursday'),
        findsOneWidget,
      );
      // Nobody supplied the chats, so nothing can be shared.
      expect(find.text('Share in a chat'), findsNothing);
      await tester.pageBack();
      await tester.pumpAndSettle();
      expect(find.textContaining('Solved in 1:'), findsOneWidget);
    });

    testWidgets('leads on to a practice puzzle of the chosen size', (
      tester,
    ) async {
      final app = CampfireApp(
        repository: knownCampfire(game: solvedCampfireGame(hints: 2)),
      );
      await app.pump(tester);
      expect(find.text('3:42'), findsOneWidget);
      expect(find.text('2 hints'), findsOneWidget);
      await tester.tap(find.text('Play another one'));
      await tester.pumpAndSettle();
      expect(find.text('6 camps'), findsOneWidget);
      expect(find.text('7 camps'), findsOneWidget);
      await tester.tap(find.text('Large'));
      await tester.pumpAndSettle();
      expect(app.location, matches(RegExp(r'^/campfire/p-[1-9]\d{0,7}-8$')));
      expect(find.text('Practice · 8 camps'), findsOneWidget);
      // It took the place of the solved one.
      await tester.pageBack();
      await tester.pumpAndSettle();
      expect(app.location, '/');
    });
  });

  group('sharing', () {
    Future<(CampfireApp, FakeCampfireChatPicker)> open(
      WidgetTester tester, {
      void Function(FakeCampfireChatPicker picker)? arrange,
    }) async {
      final picker = FakeCampfireChatPicker();
      arrange?.call(picker);
      final app = CampfireApp(
        repository: knownCampfire(game: solvedCampfireGame()),
        picker: picker,
      );
      await app.pump(tester);
      await tester.tap(find.text('Share in a chat'));
      await tester.pumpAndSettle();
      return (app, picker);
    }

    testWidgets('sends to the chosen chat', (tester) async {
      final (_, picker) = await open(tester);
      await tester.tap(find.text('@river'));
      await tester.pumpAndSettle();
      expect(picker.shared, [('c-2', campfireDailyId)]);
      expect(find.text('Sent to @river'), findsOneWidget);
      expect(find.text('@sam'), findsNothing);
    });

    testWidgets('closes after a successful share when the page above leaves', (
      tester,
    ) async {
      final gate = Completer<void>();
      final (_, picker) = await open(
        tester,
        arrange: (picker) => picker.sendGate = gate,
      );
      final navigator = Navigator.of(tester.element(find.text('@sam')));
      await tester.tap(find.text('@sam'));
      await tester.pump();
      navigator
          .push<void>(
            MaterialPageRoute<void>(
              settings: const RouteSettings(name: '/cover'),
              builder: (_) => const Scaffold(body: Text('Covering page')),
            ),
          )
          .ignore();
      await tester.pumpAndSettle();
      gate.complete();
      await tester.pumpAndSettle();
      expect(find.text('Covering page'), findsOneWidget);
      expect(picker.shared, [('c-1', campfireDailyId)]);

      navigator.pop();
      await tester.pumpAndSettle();
      expect(find.text('@sam'), findsNothing);
      expect(find.text('Sent to @sam'), findsOneWidget);
      expect(picker.shared, [('c-1', campfireDailyId)]);
    });

    testWidgets('says when it failed, and can be tried again', (tester) async {
      final (_, picker) = await open(
        tester,
        arrange: (picker) =>
            picker.sendFailure = const RelayFailure(RelayErrorCode.storage),
      );
      await tester.tap(find.text('@sam'));
      await tester.pumpAndSettle();
      expect(find.byIcon(Icons.error_rounded), findsOneWidget);
      picker.sendFailure = null;
      await tester.tap(find.text('@sam'));
      await tester.pumpAndSettle();
      expect(picker.shared, [('c-1', campfireDailyId)]);
    });

    testWidgets('says when there is no chat', (tester) async {
      await open(tester, arrange: (picker) => picker.list = []);
      expect(find.text('You have no chats yet.'), findsOneWidget);
    });

    testWidgets('loads the chats again after an error', (tester) async {
      final (_, picker) = await open(
        tester,
        arrange: (picker) =>
            picker.listFailure = const RelayFailure(RelayErrorCode.storage),
      );
      picker.listFailure = null;
      await tester.tap(find.text('Retry'));
      await tester.pumpAndSettle();
      expect(find.text('@sam'), findsOneWidget);
    });
  });

  group('nights', () {
    testWidgets('show strip text for each night and none for practice', (
      tester,
    ) async {
      final repo = knownCampfire();
      for (final (night, title, body, angle) in [
        (const ClearNight(), 'Clear night', 'Nothing extra tonight.', null),
        (
          RainNight([1, 9]),
          'Rainy night',
          'No fire burns on a wet square.',
          null,
        ),
        (
          const WindNight(falling: true),
          'Windy night',
          'No two fires on one line of the wind. '
              'It blows from top left to bottom right.',
          math.pi / 4,
        ),
        (
          const WindNight(falling: false),
          'Windy night',
          'No two fires on one line of the wind. '
              'It blows from top right to bottom left.',
          3 * math.pi / 4,
        ),
        (
          SmokeNight([9]),
          'Smoky night',
          'One fire next to each smoking square (corners count), none on it.',
          null,
        ),
      ]) {
        repo.games[campfireDailyId] = campfireGame(night: night);
        await CampfireApp(repository: repo).pump(tester);
        expect(find.byType(CampfireNightStrip), findsOneWidget);
        expect(find.text(title), findsOneWidget);
        expect(find.text(body), findsOneWidget);
        if (angle != null) {
          final transform = tester.widget<Transform>(
            find.descendant(
              of: find.byType(CampfireNightStrip),
              matching: find.byType(Transform),
            ),
          );
          expect(
            transform.transform.entry(0, 0),
            closeTo(math.cos(angle), 0.01),
          );
          expect(
            transform.transform.entry(1, 0),
            closeTo(math.sin(angle), 0.01),
          );
        }
      }

      await CampfireApp(repository: knownCampfire())
          .pump(tester, puzzleId: 'p-48213-7');
      expect(find.byType(CampfireNightStrip), findsNothing);
      expect(find.text('Clear night'), findsNothing);
    });

    testWidgets('read wet and smoking squares in the existing order', (
      tester,
    ) async {
      final handle = tester.ensureSemantics();
      final camp = areasOf(7)[9] + 1;
      await CampfireApp(
        repository: knownCampfire(game: campfireGame(night: RainNight([9]))),
      ).pump(tester);
      expect(
        tester.getSemantics(campfireSquare(9)),
        matchesSemantics(
          label: 'Row 2, column 3, camp $camp, wet',
          value: 'Empty',
          isButton: true,
          hasTapAction: true,
          hasLongPressAction: true,
          onTapHint: 'change it',
          onLongPressHint: 'set a fire',
        ),
      );
      await tester.longPress(campfireSquare(9));
      await tester.pumpAndSettle();
      expect(
        tester.getSemantics(campfireSquare(9)).value,
        'Fire, breaks a rule',
      );
      expect(find.text('A fire is on a wet square.'), findsOneWidget);

      await CampfireApp(
        repository: knownCampfire(game: campfireGame(night: SmokeNight([9]))),
      ).pump(tester);
      expect(
        tester.getSemantics(campfireSquare(9)),
        matchesSemantics(
          label: 'Row 2, column 3, camp $camp, smoking',
          value: 'Empty',
          isButton: true,
          hasTapAction: true,
          hasLongPressAction: true,
          onTapHint: 'change it',
          onLongPressHint: 'set a fire',
        ),
      );
      handle.dispose();
    });

    testWidgets('explain wind, smoking square, smoke pair and missing smoke', (
      tester,
    ) async {
      // Wind pair: (0,1)=1 and (2,3)=15 on a 7x7 board (different camps/rows/cols).
      await CampfireApp(
        repository: knownCampfire(
          game: campfireGame(night: const WindNight(falling: true)),
        ),
      ).pump(tester);
      await tester.longPress(campfireSquare(1));
      await tester.longPress(campfireSquare(17));
      await tester.pumpAndSettle();
      expect(
        find.text('Two fires are on one line of the wind.'),
        findsOneWidget,
      );

      // Fire directly on a smoking square (alone).
      await CampfireApp(
        repository: knownCampfire(game: campfireGame(night: SmokeNight([9]))),
      ).pump(tester);
      await tester.longPress(campfireSquare(9));
      await tester.pumpAndSettle();
      expect(find.text('A fire is on a smoking square.'), findsOneWidget);

      // Two fires next to a smoking square (9 = row 1 col 2 -> (0,1)=1 and (2,3)=17).
      await CampfireApp(
        repository: knownCampfire(game: campfireGame(night: SmokeNight([9]))),
      ).pump(tester);
      await tester.longPress(campfireSquare(1));
      await tester.longPress(campfireSquare(17));
      await tester.pumpAndSettle();
      expect(
        find.text('More than one fire is next to a smoking square.'),
        findsOneWidget,
      );

      // Smoke without a fire once all 7 rows have a fire.
      await CampfireApp(
        repository: knownCampfire(
          game: campfireGame(
            night: SmokeNight([6]),
            fires: solutionOf(7).take(6),
          ),
        ),
      ).pump(tester);
      expect(
        find.text('A smoking square has no fire next to it.'),
        findsNothing,
      );
      await tester.longPress(campfireSquare(solutionOf(7).last));
      await tester.pumpAndSettle();
      expect(
        find.text('A smoking square has no fire next to it.'),
        findsOneWidget,
      );
    });

    testWidgets('help sheet lists and scrolls through all four nights', (
      tester,
    ) async {
      await CampfireApp(repository: knownCampfire()).pump(tester);
      await tester.tap(find.byTooltip('How to play'));
      await tester.pumpAndSettle();
      await tester.ensureVisible(find.text('Smoky night'));
      await tester.pumpAndSettle();
      expect(find.text('Every day is another night'), findsOneWidget);
      expect(find.text('Clear night'), findsAtLeastNWidgets(1));
      expect(find.text('Nothing extra.'), findsOneWidget);
      expect(find.text('Rainy night'), findsOneWidget);
      expect(find.text('No fire burns on a wet square.'), findsOneWidget);
      expect(find.text('Windy night'), findsOneWidget);
      expect(
        find.text('No two fires on one line of the wind.'),
        findsOneWidget,
      );
      expect(find.text('Smoky night'), findsOneWidget);
      expect(
        find.text(
          'Exactly one fire next to each smoking square (corners count), '
          'none on it.',
        ),
        findsOneWidget,
      );
      await tester.tap(find.text('Got it'));
      await tester.pumpAndSettle();
      expect(find.text('Every day is another night'), findsNothing);
    });

    testWidgets('solved view says Tomorrow is another night only for today', (
      tester,
    ) async {
      await CampfireApp(repository: knownCampfire(game: solvedCampfireGame()))
          .pump(tester);
      expect(find.text('Tomorrow is another night.'), findsOneWidget);

      await CampfireApp(
        repository: knownCampfire(
          game: solvedCampfireGame(puzzleId: 'd-2026-12-30'),
        ),
      ).pump(tester, puzzleId: 'd-2026-12-30');
      expect(find.text('Tomorrow is another night.'), findsNothing);

      await CampfireApp(
        repository: knownCampfire(
          game: solvedCampfireGame(puzzleId: 'p-48213-7'),
        ),
      ).pump(tester, puzzleId: 'p-48213-7');
      expect(find.text('Tomorrow is another night.'), findsNothing);
    });

    testWidgets('tile on Chats never names the night', (tester) async {
      await CampfireApp(
        repository: knownCampfire(game: campfireGame(night: RainNight([1, 2]))),
      ).pump(tester, puzzleId: null);
      expect(find.text('Campfire'), findsOneWidget);
      expect(find.textContaining('Rainy'), findsNothing);
      expect(find.textContaining('wet'), findsNothing);
    });
  });
}
