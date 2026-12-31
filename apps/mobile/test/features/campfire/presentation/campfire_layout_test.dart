import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:relay/core/errors/relay_failure.dart';
import 'package:relay/core/ui/theme/relay_look.dart';
import 'package:relay/features/campfire/domain/campfire_game.dart';
import 'package:relay/features/campfire/presentation/widgets/campfire_actions.dart';
import 'package:relay/features/campfire/presentation/widgets/campfire_board.dart';
import 'package:relay/features/campfire/presentation/widgets/campfire_play_view.dart';

import '../../../core/ui/goldens/golden_harness.dart';
import '../../../support/campfire_app.dart';

/// The words on the page that lost a part: cut, or broken inside a word.
List<String> _cutTexts(WidgetTester tester) => [
  for (final element in find.byType(RichText).evaluate())
    if (element.widget case final RichText text
        when text.text.style?.fontFamily != 'MaterialIcons')
      if (_isCut(text, element.renderObject! as RenderBox))
        text.text.toPlainText(),
];

bool _isCut(RichText text, RenderBox box) {
  final painter = TextPainter(
    text: text.text,
    textDirection: TextDirection.ltr,
    textScaler: text.textScaler,
    maxLines: text.maxLines,
  )..layout(maxWidth: box.size.width + 0.5);
  final cut =
      painter.didExceedMaxLines ||
      painter.minIntrinsicWidth > box.size.width + 0.5;
  painter.dispose();
  return cut;
}

double _square(WidgetTester tester) => tester.getSize(campfireSquare(0)).width;

void main() {
  // The font of the tests is much wider than the real ones.
  setUpAll(loadGoldenFonts);

  group('a square is a touch target where the page is wide enough', () {
    for (final (width, puzzleId, atLeast) in [
      (320.0, 'p-1-6', 48.0),
      (360.0, 'p-1-6', 48.0),
      (360.0, 'p-1-7', 48.0),
      (392.0, 'p-1-8', 48.0),
      // No room for 48: all of the width but a small edge.
      (320.0, 'p-1-7', 312 / 7),
      (320.0, 'p-1-8', 39.0),
      (360.0, 'p-1-8', 44.0),
    ]) {
      testWidgets('$puzzleId at $width', (tester) async {
        await CampfireApp(repository: knownCampfire())
            .pump(tester, puzzleId: puzzleId, size: Size(width, 640));
        expect(_square(tester), greaterThanOrEqualTo(atLeast - 0.01));
        expect(tester.takeException(), isNull);
      });
    }
  });

  testWidgets('board and actions are in sight together at 360x640', (
    tester,
  ) async {
    await CampfireApp(repository: knownCampfire())
        .pump(tester, size: const Size(360, 640));
    final last = tester.getRect(campfireSquare(48));
    expect(last.bottom, lessThan(tester.getRect(find.text('Undo')).top));
    expect(tester.getRect(find.text('Clear')).bottom, lessThan(640));
  });

  final pages = <String, CampfireGame? Function()>{
    'fresh board': () => null,
    'solved': () => solvedCampfireGame(
      active: const Duration(hours: 1, minutes: 3, seconds: 42),
      hints: 12,
    ),
  };
  for (final MapEntry(key: name, value: game) in pages.entries) {
    for (final (size, scale) in [
      (const Size(360, 640), 1.0),
      (const Size(360, 640), 2.0),
      (const Size(320, 568), 2.0),
      (const Size(740, 360), 1.0),
      (const Size(1024, 1366), 1.0),
    ]) {
      testWidgets('$name fits $size at ${scale}x', (tester) async {
        final app = CampfireApp(
          repository: knownCampfire(game: game()),
          picker: FakeCampfireChatPicker(),
        );
        await app.pump(tester, size: size, textScale: scale);
        expect(tester.takeException(), isNull);
        expect(_cutTexts(tester), isEmpty);
      });
    }
  }

  testWidgets('a mistake and a failed save fit large text', (tester) async {
    final app = CampfireApp(repository: knownCampfire());
    await app.pump(tester, size: const Size(320, 568), textScale: 2);
    await tester.ensureVisible(campfireSquare(1));
    await tester.longPress(campfireSquare(0));
    await tester.longPress(campfireSquare(1));
    await tester.pumpAndSettle();
    expect(
      find.textContaining('Two fires are in the same row.'),
      findsOneWidget,
    );
    expect(_cutTexts(tester), isEmpty);
    app.repository.failure = StateError('storage');
    await tester.ensureVisible(campfireSquare(1));
    await tester.tap(campfireSquare(1));
    await tester.pumpAndSettle();
    expect(find.text("Your last change isn't saved."), findsOneWidget);
    expect(_cutTexts(tester), isEmpty);
    expect(tester.takeException(), isNull);
  });

  for (final (sheet, open) in [
    ('How to play', find.byTooltip('How to play')),
    ('Practice puzzle', find.text('Play another one')),
    ('Share in a chat', find.text('Share in a chat')),
  ]) {
    testWidgets('$sheet fits large text at 320', (tester) async {
      await CampfireApp(
        repository: knownCampfire(game: solvedCampfireGame()),
        picker: FakeCampfireChatPicker(),
      ).pump(tester, size: const Size(320, 568), textScale: 2);
      await tester.ensureVisible(open);
      await tester.tap(open);
      await tester.pumpAndSettle();
      expect(tester.takeException(), isNull);
      expect(_cutTexts(tester), isEmpty);
    });
  }

  for (final look in RelayLook.values) {
    testWidgets('controls are large and named in ${look.name}', (tester) async {
      final handle = tester.ensureSemantics();
      await CampfireApp(
        repository: knownCampfire(
          game: campfireGame(marks: [1, 2, 3], fires: [10]),
        ),
      ).pump(tester, look: look);
      await expectLater(tester, meetsGuideline(androidTapTargetGuideline));
      await expectLater(tester, meetsGuideline(labeledTapTargetGuideline));
      await expectLater(tester, meetsGuideline(textContrastGuideline));
      handle.dispose();
    });

    testWidgets('rain and smoke boards pass contrast in ${look.name}', (
      tester,
    ) async {
      final handle = tester.ensureSemantics();
      for (final night in [
        RainNight([1, 9]),
        SmokeNight([9]),
      ]) {
        await CampfireApp(
          repository: knownCampfire(
            game: campfireGame(night: night, marks: [1], fires: [9]),
          ),
        ).pump(tester, look: look);
        await expectLater(tester, meetsGuideline(textContrastGuideline));
      }
      handle.dispose();
    });
  }

  testWidgets('360x640 keeps strip and board without moving the board', (
    tester,
  ) async {
    await CampfireApp(
      repository: knownCampfire(game: campfireGame(night: RainNight([1]))),
    ).pump(tester, size: const Size(360, 640));
    final board = find.byType(CampfireBoard);
    final before = tester.getTopLeft(board);
    expect(
      tester.getRect(campfireSquare(48)).bottom,
      lessThan(tester.getRect(find.text('Undo')).top),
    );
    expect(
      find.text('One fire in each row, column and camp. Fires never touch.'),
      findsNothing,
    );
    await tester.longPress(campfireSquare(0));
    await tester.longPress(campfireSquare(1));
    await tester.pumpAndSettle();
    expect(tester.getTopLeft(board), before);
    await tester.ensureVisible(
      find.textContaining('A fire is on a wet square.'),
    );
    expect(_cutTexts(tester), isEmpty);
  });

  testWidgets('compact night shows no rule below the board', (tester) async {
    for (final scale in [1.0, 2.0]) {
      await CampfireApp(
        repository: knownCampfire(game: campfireGame(night: RainNight([1]))),
      ).pump(tester, size: const Size(320, 568), textScale: scale);
      expect(
        find.text('One fire in each row, column and camp. Fires never touch.'),
        findsNothing,
      );
      expect(_cutTexts(tester), isEmpty);
      expect(tester.takeException(), isNull);
    }
  });

  testWidgets('all nights fit 320 wide at 200% text', (tester) async {
    for (final night in [
      const ClearNight(),
      RainNight([1, 9]),
      const WindNight(falling: true),
      const WindNight(falling: false),
      SmokeNight([9]),
    ]) {
      await CampfireApp(
        repository: knownCampfire(game: campfireGame(night: night)),
      ).pump(tester, size: const Size(320, 568), textScale: 2);
      expect(tester.takeException(), isNull);
      expect(_cutTexts(tester), isEmpty);
    }
  });

  group('360x640 with system bars', () {
    Future<CampfireApp> pumpWithBars(
      WidgetTester tester, {
      CampfireGame? game,
      double textScale = 1,
    }) async {
      final app = CampfireApp(repository: knownCampfire(game: game));
      tester.view.devicePixelRatio = 1;
      final ratio = tester.view.devicePixelRatio;
      final bars = FakeViewPadding(top: 24 * ratio, bottom: 48 * ratio);
      tester.view
        ..padding = bars
        ..viewPadding = bars;
      await app.pump(tester, size: const Size(360, 640), textScale: textScale);
      return app;
    }

    CampfireGame nineCampDaily(CampfireNight night) => CampfireGame(
      puzzleId: campfireDailyId,
      size: 9,
      areas: [for (var i = 0; i < 81; i++) i ~/ 9],
      cells: campfireCells(9),
      night: night,
    );

    final nights = <(String, CampfireNight)>[
      ('clear', const ClearNight()),
      ('rain', RainNight([1, 9])),
      ('wind', const WindNight(falling: true)),
      ('smoke', SmokeNight([9])),
    ];
    for (final size in [7, 9]) {
      for (final (name, night) in nights) {
        testWidgets('$size camps on $name night fits above actions', (
          tester,
        ) async {
          await pumpWithBars(
            tester,
            game: size == 7 ? campfireGame(night: night) : nineCampDaily(night),
          );
          final boardRect = tester.getRect(find.byType(CampfireBoard));
          final playRect = tester.getRect(find.byType(CampfirePlayView));
          final actionsRect = tester.getRect(find.byType(CampfireActions));
          expect(boardRect.bottom, lessThanOrEqualTo(playRect.bottom));
          expect(boardRect.bottom, lessThan(actionsRect.top));
          if (size == 7) {
            expect(_square(tester), greaterThanOrEqualTo(48.0 - 0.01));
          } else {
            expect(boardRect.width, greaterThanOrEqualTo(360 - 32 - 0.01));
          }
          expect(tester.takeException(), isNull);
          expect(_cutTexts(tester), isEmpty);
        });
      }
    }

    for (final scale in [1.0, 2.0]) {
      testWidgets(
        'broken rule sits above board without moving it (${scale}x)',
        (tester) async {
          await pumpWithBars(tester, textScale: scale);
          final board = find.byType(CampfireBoard);
          final before = tester.getRect(board);
          final playRect = tester.getRect(find.byType(CampfirePlayView));
          await tester.longPress(campfireSquare(0));
          await tester.longPress(campfireSquare(6));
          await tester.pumpAndSettle();
          expect(tester.getRect(board), before);
          final note = find.text('Two fires are in the same row.');
          expect(note, findsOneWidget);
          final noteRect = tester.getRect(note);
          expect(noteRect.top, greaterThanOrEqualTo(playRect.top));
          expect(noteRect.bottom, lessThanOrEqualTo(before.top));
          if (scale == 1.0) {
            expect(noteRect.bottom, lessThanOrEqualTo(playRect.bottom));
          }
          expect(tester.takeException(), isNull);
          expect(_cutTexts(tester), isEmpty);
        },
      );
    }

    testWidgets(
      'rain night shows wet first and reads wet, row and touch once',
      (tester) async {
        final handle = tester.ensureSemantics();
        try {
          await pumpWithBars(tester, game: campfireGame(night: RainNight([1])));
          await tester.longPress(campfireSquare(0));
          await tester.longPress(campfireSquare(1));
          await tester.pumpAndSettle();
          expect(find.text('A fire is on a wet square.'), findsOneWidget);
          expect(find.text('Two fires are in the same row.'), findsNothing);
          expect(find.text('Two fires touch.'), findsNothing);
          final live = find.bySemanticsLabel(
            RegExp('A fire is on a wet square.'),
          );
          expect(live, findsOneWidget);
          final semantics = tester.getSemantics(live);
          expect(semantics.label, contains('A fire is on a wet square.'));
          expect(semantics.label, contains('Two fires are in the same row.'));
          expect(semantics.label, contains('Two fires touch.'));
          expect(semantics.flagsCollection.isLiveRegion, isTrue);
          expect(find.bySemanticsLabel(RegExp('Rainy night')), findsNothing);
        } finally {
          handle.dispose();
        }
      },
    );

    testWidgets('hint shows in place of the strip above the board', (
      tester,
    ) async {
      await pumpWithBars(tester);
      final board = find.byType(CampfireBoard);
      final before = tester.getRect(board);
      final playRect = tester.getRect(find.byType(CampfirePlayView));
      await tester.tap(find.text('Hint'));
      await tester.pumpAndSettle();
      expect(tester.getRect(board), before);
      final hint = find.text('Hint: a fire goes in row 1, column 1.');
      expect(hint, findsOneWidget);
      final hintRect = tester.getRect(hint);
      expect(hintRect.top, greaterThanOrEqualTo(playRect.top));
      expect(hintRect.bottom, lessThanOrEqualTo(before.top));
      expect(hintRect.bottom, lessThanOrEqualTo(playRect.bottom));
      expect(_cutTexts(tester), isEmpty);
    });

    testWidgets('save trouble scrolls banner into view', (tester) async {
      final app = await pumpWithBars(tester);
      final playRect = tester.getRect(find.byType(CampfirePlayView));
      app.repository.failure = const RelayFailure(RelayErrorCode.storage);
      await tester.tap(campfireSquare(0));
      await tester.pumpAndSettle();
      expect(find.text("Your last change isn't saved."), findsOneWidget);
      expect(
        tester.getRect(find.text('Retry')).bottom,
        lessThanOrEqualTo(playRect.bottom),
      );
      app.repository.failure = null;
      await tester.tap(find.text('Retry'));
      await tester.pumpAndSettle();
      expect(find.text("Your last change isn't saved."), findsNothing);
      expect(
        find.text('One fire in each row, column and camp. Fires never touch.'),
        findsNothing,
      );
      expect(tester.takeException(), isNull);
    });
  });
}
