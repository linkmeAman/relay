import 'package:flutter/semantics.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:relay/features/campfire/domain/campfire_game.dart';
import 'package:relay/features/campfire/presentation/widgets/campfire_card.dart';

import '../../../../support/campfire_fakes.dart';
import '../../../../support/pump.dart';

Future<void> _pump(
  WidgetTester tester, {
  String puzzleId = campfireDailyId,
  String? sender = '@sam',
  CampfireGame? mine,
  VoidCallback? onPlay,
  double width = 280,
  TextScaler textScaler = TextScaler.noScaling,
}) => tester.pumpWidget(
  relayTestApp(
    Scaffold(
      body: SingleChildScrollView(
        child: Align(
          alignment: Alignment.topLeft,
          child: SizedBox(
            width: width,
            child: CampfireCard(
              puzzleId: puzzleId,
              sender: sender,
              seconds: 250,
              hints: 1,
              mine: mine,
              onPlay: onPlay ?? () {},
            ),
          ),
        ),
      ),
    ),
    textScaler: textScaler,
  ),
);

/// Everything the card shows and everything a screen reader gets from it.
String _everything(WidgetTester tester) {
  final words = StringBuffer();
  for (final text in tester.widgetList<Text>(find.byType(Text))) {
    words.writeln('${text.data} ${text.semanticsLabel}');
  }
  void visit(SemanticsNode node) {
    words.writeln('${node.label} ${node.value} ${node.hint} ${node.tooltip}');
    node.visitChildren((child) {
      visit(child);
      return true;
    });
  }

  visit(tester.getSemantics(find.byType(MaterialApp)));
  return '$words';
}

void main() {
  testWidgets('never tells the time before you solved it', (tester) async {
    final handle = tester.ensureSemantics();
    var played = 0;
    for (final mine in [
      null,
      campfireGame(marks: [1], active: const Duration(seconds: 9)),
    ]) {
      await _pump(tester, mine: mine, onPlay: () => played += 1);
      expect(find.text('Campfire · December 31'), findsOneWidget);
      expect(
        find.text('@sam solved it. Solve it too to compare.'),
        findsOneWidget,
      );
      final everything = _everything(tester);
      for (final secret in ['4:10', '4 minutes', '10 seconds', '1 hint']) {
        expect(everything, isNot(contains(secret)));
      }
      await tester.tap(find.text('Play'));
    }
    expect(played, 2);
    handle.dispose();
  });

  testWidgets('shows both times once you solved it', (tester) async {
    final handle = tester.ensureSemantics();
    await _pump(tester, mine: solvedCampfireGame());
    expect(find.text('You both solved it'), findsOneWidget);
    expect(find.text('3:42 · no hints'), findsOneWidget);
    expect(find.text('4:10 · 1 hint'), findsOneWidget);
    expect(find.text('Play'), findsNothing);
    expect(
      find.bySemanticsLabel('@sam\n4 minutes 10 seconds · 1 hint'),
      findsOneWidget,
    );
    handle.dispose();
  });

  testWidgets('your own card has your time', (tester) async {
    await _pump(tester, sender: null, mine: solvedCampfireGame());
    expect(find.text('You solved it in 4:10'), findsOneWidget);
    expect(find.text('1 hint'), findsOneWidget);
    expect(find.text('Play'), findsNothing);
  });

  testWidgets('names a practice puzzle and one it does not know', (
    tester,
  ) async {
    await _pump(tester, puzzleId: 'p-48213-7');
    expect(find.text('Campfire · Practice'), findsOneWidget);
    await _pump(tester, puzzleId: 'x');
    expect(find.text('Campfire'), findsOneWidget);
  });

  testWidgets('fits a narrow bubble with large text', (tester) async {
    for (final mine in [null, solvedCampfireGame()]) {
      await _pump(
        tester,
        sender: '@averylongusername_1234567890',
        mine: mine,
        width: 230,
        textScaler: doubleTextScaler,
      );
      expect(tester.takeException(), isNull);
    }
  });
}
