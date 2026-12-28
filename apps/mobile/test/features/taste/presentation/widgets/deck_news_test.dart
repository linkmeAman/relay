import 'package:flutter_test/flutter_test.dart';
import 'package:intl/date_symbol_data_local.dart';
import 'package:material_ui/material_ui.dart';
import 'package:relay/features/taste/domain/taste_models.dart';
import 'package:relay/features/taste/presentation/taste_routes.dart';
import 'package:relay/features/taste/presentation/widgets/answer_buttons.dart';
import 'package:relay/features/taste/presentation/widgets/introduction_watch.dart';
import 'package:relay/features/taste/presentation/widgets/swipe_deck.dart';

import '../../../../support/taste_app.dart';

void main() {
  setUpAll(initializeDateFormatting);

  late FakeTasteRepository area;
  late TasteApp app;

  Future<void> open(
    WidgetTester tester, {
    TasteIntroduction? introduction,
    double textScale = 1,
    bool stillness = false,
  }) async {
    area = FakeTasteRepository(tasteMember(), cards: 40)
      ..answerCards(23)
      ..introductionState = (
        introduction: introduction,
        reason: introduction == null ? NoIntroduction.waiting : null,
      );
    app = TasteApp(area);
    await app.pump(
      tester,
      name: TasteRoutes.deckName,
      textScale: textScale,
      stillness: stillness,
    );
  }

  Future<void> turnsUp(WidgetTester tester, TasteIntroduction found) async {
    area.introductionState = (introduction: found, reason: null);
    await tester.pump(IntroductionWatch.every);
    await tester.pumpAndSettle();
  }

  testWidgets('somebody found while sorting: said above the cards, once', (
    tester,
  ) async {
    await open(tester);
    expect(find.text('See'), findsNothing);
    await turnsUp(tester, tasteIntroduction());
    expect(find.text('We found somebody'), findsOneWidget);
    expect(app.location, '/memes/cards', reason: 'nobody is taken away');
    await tapText(tester, 'See');
    expect(app.location, '/memes/introduction');
    expect(find.text('Mango'), findsWidgets);
    app.router.pop();
    await tester.pumpAndSettle();
    expect(app.location, '/memes/cards');
    expect(find.text('We found somebody'), findsNothing);
    await tester.pump(IntroductionWatch.every);
    await tester.pumpAndSettle();
    expect(find.text('See'), findsNothing, reason: 'it is no news any more');
  });

  testWidgets('it comes and goes on a page of any height', (tester) async {
    for (var height = 420.0; height <= 900; height += 20) {
      await tester.pumpWidget(const SizedBox());
      usePhone(tester, Size(392, height));
      await open(tester, stillness: height % 40 == 0);
      await turnsUp(tester, tasteIntroduction());
      expect(tester.takeException(), isNull, reason: 'came at $height');
      await tester.tap(find.text('See'));
      await tester.pumpAndSettle();
      expect(tester.takeException(), isNull, reason: 'opened at $height');
      app.router.pop();
      await tester.pumpAndSettle();
      expect(tester.takeException(), isNull, reason: 'back at $height');
      expect(find.text('See'), findsNothing);
      await tapText(tester, 'Not for me');
      expect(area.kept, hasLength(24));
    }
  });

  testWidgets('both said yes while sorting', (tester) async {
    await open(
      tester,
      introduction: tasteIntroduction(reply: IntroductionReply.interested),
    );
    expect(find.text('See'), findsNothing);
    await turnsUp(
      tester,
      tasteIntroduction(
        reply: IntroductionReply.interested,
        conversationId: 'c-9',
      ),
    );
    expect(find.text('You and Mango both said yes'), findsOneWidget);
    await tapText(tester, 'See');
    await tapText(tester, 'Open the chat');
    expect(app.opened, ['c-9']);
  });

  testWidgets('what the first page showed already is no news', (tester) async {
    for (final known in [
      tasteIntroduction(),
      tasteIntroduction(conversationId: 'c-9'),
    ]) {
      await tester.pumpWidget(const SizedBox());
      await open(tester, introduction: known);
      await tester.pump(IntroductionWatch.every);
      await tester.pumpAndSettle();
      expect(find.text('See'), findsNothing);
    }
  });

  for (final (size, textScale) in [
    (const Size(360, 640), 1.0),
    (const Size(360, 640), 2.0),
    (const Size(320, 568), 2.0),
    (const Size(568, 320), 2.0),
  ]) {
    testWidgets('the banner leaves the card and the answers their room, '
        '${size.width.round()}x${size.height.round()}, text $textScale', (
      tester,
    ) async {
      usePhone(tester, size);
      await open(tester, textScale: textScale);
      await turnsUp(tester, tasteIntroduction());
      expect(tester.takeException(), isNull);
      expect(find.text('We found somebody'), findsOneWidget);
      expect(
        tester.getSize(find.byKey(const ValueKey('top-card'))).height,
        greaterThan(100),
      );
      await tapText(tester, 'I like it');
      expect(area.kept, hasLength(24));
      await tester.tap(find.text('See').hitTestable());
      await tester.pumpAndSettle();
      expect(app.location, '/memes/introduction');
      expect(tester.takeException(), isNull);
    });
  }

  testWidgets(
    'news arriving during a drag waits until gesture and animation end',
    (tester) async {
      await open(tester);
      final button = find.widgetWithText(AnswerButton, 'I like it');
      final beforeButton = tester.getRect(button);

      final drag = await tester.startGesture(
        tester.getCenter(find.byType(SwipeDeck)),
      );
      await drag.moveBy(const Offset(250, 0));
      await tester.pump();

      area.introductionState = (
        introduction: tasteIntroduction(),
        reason: null,
      );
      await tester.pump(IntroductionWatch.every);
      await tester.pump();
      expect(find.text('We found somebody'), findsNothing);
      expect(tester.getRect(button), beforeButton);

      await drag.up();
      await tester.pump();
      expect(area.kept, hasLength(24), reason: 'the answer counts');
      expect(
        find.text('We found somebody'),
        findsNothing,
        reason: 'waits while the card flies',
      );

      await tester.pumpAndSettle();
      expect(find.text('We found somebody'), findsOneWidget);

      // Cancelled drag: waits until the card has returned to rest.
      area.introductionState = (
        introduction: null,
        reason: NoIntroduction.waiting,
      );
      final cancel = await tester.startGesture(
        tester.getCenter(find.byType(SwipeDeck)),
      );
      await cancel.moveBy(const Offset(40, 0));
      await tester.pump();
      await tester.pump(IntroductionWatch.every);
      await tester.pump();
      expect(find.text('We found somebody'), findsOneWidget);
      await cancel.up();
      await tester.pump();
      expect(find.text('We found somebody'), findsOneWidget);
      await tester.pumpAndSettle();
      expect(find.text('We found somebody'), findsNothing);
    },
  );

  testWidgets(
    'news arriving during a pressed answer button waits until finger is up '
    'and card flies',
    (tester) async {
      await open(tester);
      final card = find.byKey(const ValueKey('top-card'));
      final button = find.widgetWithText(AnswerButton, 'I like it');
      final beforeCard = tester.getRect(card);
      final beforeButton = tester.getRect(button);

      final press = await tester.startGesture(beforeButton.center);
      await tester.pump();

      area.introductionState = (
        introduction: tasteIntroduction(),
        reason: null,
      );
      await tester.pump(IntroductionWatch.every);
      await tester.pump();
      expect(find.text('We found somebody'), findsNothing);
      expect(tester.getRect(card), beforeCard);
      expect(tester.getRect(button), beforeButton);

      await press.up();
      await tester.pump();
      expect(area.kept, hasLength(24), reason: 'the answer counts');
      expect(
        find.text('We found somebody'),
        findsNothing,
        reason: 'waits while the card flies',
      );

      await tester.pumpAndSettle();
      expect(find.text('We found somebody'), findsOneWidget);
    },
  );
}
