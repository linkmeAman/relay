import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:relay/core/errors/relay_failure.dart';
import 'package:relay/features/taste/domain/taste_models.dart';
import 'package:relay/features/taste/presentation/taste_routes.dart';
import 'package:relay/features/taste/presentation/widgets/taste_picture.dart';

import '../../../support/taste_app.dart';

void main() {
  late FakeTasteRepository area;
  late TasteApp app;

  Future<void> open(
    WidgetTester tester, [
    void Function(FakeTasteRepository area)? prepare,
  ]) async {
    area = FakeTasteRepository(tasteMember());
    prepare?.call(area);
    app = TasteApp(area);
    await app.pump(tester, name: TasteRoutes.yoursName);
  }

  testWidgets('nothing yet leads to the cards', (tester) async {
    await open(tester);
    expect(find.textContaining('Nothing to count yet'), findsOneWidget);
    await tapText(tester, 'Swipe on cards');
    expect(app.location, '/memes/cards');
  });

  testWidgets('an error, then the counts', (tester) async {
    await open(
      tester,
      (area) => area
        ..answerCards(2)
        ..failures['answers'] = const RelayFailure(RelayErrorCode.network),
    );
    area.failures.clear();
    await tapText(tester, 'Retry');
    expect(find.text('You liked 0 of 2'), findsOneWidget);
    expect(find.text('Cards you liked'), findsNothing);
  });

  testWidgets('counts, words, and one answer taken back', (tester) async {
    await open(tester, (area) {
      area.answerCards(3, likes: 2);
      area.kept['card-2'] = const TasteCardAnswer(
        cardId: 'card-2',
        answer: TasteAnswer.like,
        tone: TasteTone.darkButFunny,
      );
      area.kept['card-4'] = const TasteCardAnswer(
        cardId: 'card-4',
        answer: TasteAnswer.skip,
      );
    });
    expect(find.text('You liked 2 of 3'), findsOneWidget);
    expect(find.text('1 not for you, 1 skipped'), findsOneWidget);
    expect(find.text('Dark but funny'), findsOneWidget);
    await tester.scrollUntilVisible(
      find.byKey(const ValueKey('liked-card-2')),
      200,
    );
    await tapText(tester, 'Take back');
    expect(area.kept['card-2']!.answer, TasteAnswer.none);
    await tester.drag(find.byType(CardTile).first, const Offset(0, 800));
    await tester.pumpAndSettle();
    expect(find.text('You liked 1 of 2'), findsOneWidget);
    expect(find.text('Dark but funny'), findsNothing);
  });

  testWidgets('answers the phone could not keep are tried again', (
    tester,
  ) async {
    await open(tester, (area) {
      area
        ..answerCards(2, likes: 2)
        ..failures['answer'] = const RelayFailure(RelayErrorCode.storage);
    });
    await tester.scrollUntilVisible(find.text('Take back').first, 200);
    await tester.ensureVisible(find.text('Take back').first);
    await tester.pumpAndSettle();
    await tester.tap(find.text('Take back').first);
    await tester.pumpAndSettle();
    await tester.drag(find.byType(CardTile).first, const Offset(0, 800));
    await tester.pumpAndSettle();
    expect(find.textContaining('not saved yet'), findsOneWidget);
    area.failures.clear();
    await tapText(tester, 'Retry');
    expect(find.textContaining('not saved yet'), findsNothing);
    expect(area.kept['card-1']!.answer, TasteAnswer.none);
  });

  testWidgets('a screen reader reads each card with its own button', (
    tester,
  ) async {
    final semantics = tester.ensureSemantics();
    await open(tester, (area) => area.answerCards(2, likes: 2));
    await tester.scrollUntilVisible(find.text('Take back').first, 200);
    await tester.ensureVisible(find.text('Take back').first);
    await tester.pumpAndSettle();
    final cards = [for (final card in area.cards.take(2)) card.description];
    final labels = [
      for (final node in tester.semantics.simulatedAccessibilityTraversal())
        node.label,
    ];
    // The latest answer comes first, or the order of the deck: either way a
    // card is followed by its button.
    final first = labels.indexWhere((label) => label.startsWith('Picture: '));
    final order = [
      for (final label in labels.skip(first).take(4))
        label.replaceFirst('Picture: ', ''),
    ];
    expect(order, [
      order[0],
      'Take back: ${order[0]}',
      order[2],
      'Take back: ${order[2]}',
    ]);
    expect({order[0], order[2]}, cards.toSet());
    tester.semantics.tap(find.semantics.byLabel('Take back: ${cards.first}'));
    await tester.pumpAndSettle();
    expect(area.kept['card-1']!.answer, TasteAnswer.none);
    semantics.dispose();
  });

  testWidgets('a tap shows a liked card larger, with what it shows', (
    tester,
  ) async {
    await open(tester, (area) => area.answerCards(1, likes: 1));
    final description = area.cards.first.description;
    final small = tester.getSize(find.byType(CardTile));
    await tester.scrollUntilVisible(find.byType(CardTile), 200);
    await tester.tap(find.byType(CardTile));
    await tester.pumpAndSettle();
    final large = find.descendant(
      of: find.byType(Dialog),
      matching: find.byType(Image),
    );
    expect(tester.getSize(large).width, greaterThan(small.width));
    expect(find.text(description), findsOneWidget);
    await tapText(tester, 'Close');
    expect(find.byType(Dialog), findsNothing);
  });

  testWidgets('a liked card whose picture fails still says what it shows', (
    tester,
  ) async {
    await open(tester, (area) {
      area
        ..answerCards(1, likes: 1)
        ..failures['picture'] = const RelayFailure(RelayErrorCode.network);
    });
    await tester.scrollUntilVisible(find.byType(CardTile), 200);
    expect(find.text(area.cards.first.description), findsOneWidget);
    area.failures.clear();
    await tester.tap(find.byTooltip('Load the picture again'));
    await tester.pumpAndSettle();
    expect(find.text(area.cards.first.description), findsNothing);
  });
}
