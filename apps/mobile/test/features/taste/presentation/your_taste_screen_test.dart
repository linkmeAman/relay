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
}
