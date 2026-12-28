import 'dart:async';

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:intl/date_symbol_data_local.dart';
import 'package:material_ui/material_ui.dart';
import 'package:relay/core/l10n/app_localizations.dart';
import 'package:relay/core/ui/motion/relay_motion.dart';
import 'package:relay/core/ui/theme/app_theme.dart';
import 'package:relay/core/ui/theme/relay_look.dart';
import 'package:relay/features/taste/application/taste_deck.dart';
import 'package:relay/features/taste/application/taste_pictures.dart';
import 'package:relay/features/taste/domain/taste_models.dart';
import 'package:relay/features/taste/presentation/taste_routes.dart';
import 'package:relay/features/taste/presentation/widgets/answer_buttons.dart';
import 'package:relay/features/taste/presentation/widgets/deck_notes.dart';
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
      final beforeDeck = tester.getRect(find.byType(SwipeDeck));
      final beforeButton = tester.getRect(button);

      final drag = await tester.startGesture(
        tester.getCenter(find.byType(SwipeDeck)),
      );
      await drag.moveBy(const Offset(24, 0));
      await drag.moveBy(const Offset(226, 0));
      await tester.pump();

      area.introductionState = (
        introduction: tasteIntroduction(),
        reason: null,
      );
      await tester.pump(IntroductionWatch.every);
      await tester.pump();
      expect(find.text('We found somebody'), findsNothing);
      expect(tester.getRect(find.byType(SwipeDeck)), beforeDeck);
      expect(tester.getRect(button), beforeButton);

      await drag.up();
      await tester.pump();
      expect(area.kept, hasLength(24), reason: 'the answer counts');
      expect(
        find.text('We found somebody'),
        findsNothing,
        reason: 'waits while the card flies',
      );
      expect(tester.getRect(find.byType(SwipeDeck)), beforeDeck);
      expect(tester.getRect(button), beforeButton);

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
      await cancel.moveBy(const Offset(24, 0));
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
      final deck = find.byType(SwipeDeck);
      final button = find.widgetWithText(AnswerButton, 'I like it');
      final beforeDeck = tester.getRect(deck);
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
      expect(tester.getRect(deck), beforeDeck);
      expect(tester.getRect(button), beforeButton);

      await press.up();
      await tester.pump();
      expect(area.kept, hasLength(24), reason: 'the answer counts');
      expect(
        find.text('We found somebody'),
        findsNothing,
        reason: 'waits while the card flies',
      );
      expect(tester.getRect(deck), beforeDeck);
      expect(tester.getRect(button), beforeButton);

      await tester.pumpAndSettle();
      expect(find.text('We found somebody'), findsOneWidget);
    },
  );

  testWidgets('news arriving during card flight waits until flight ends', (
    tester,
  ) async {
    await open(tester);
    final deck = find.byType(SwipeDeck);
    final button = find.widgetWithText(AnswerButton, 'I like it');
    final beforeDeck = tester.getRect(deck);
    final beforeButton = tester.getRect(button);

    final gate = Completer<void>();
    area.gates['introduction'] = gate;
    await tester.pump(IntroductionWatch.every);
    await tester.tap(button);
    await tester.pump();

    area.introductionState = (introduction: tasteIntroduction(), reason: null);
    gate.complete();
    area.gates.remove('introduction');
    await tester.pump(const Duration(milliseconds: 100));
    await tester.pump();
    expect(area.kept, hasLength(24), reason: 'the answer counts');
    expect(
      find.text('We found somebody'),
      findsNothing,
      reason: 'waits while the card flies',
    );
    expect(tester.getRect(deck), beforeDeck);
    expect(tester.getRect(button), beforeButton);

    await tester.pumpAndSettle();
    expect(find.text('We found somebody'), findsOneWidget);
  });

  testWidgets(
    'banner arrives after 20th answer card flew while deck was replaced '
    'and Sort more memes was tapped',
    (tester) async {
      area = FakeTasteRepository(tasteMember(), cards: 25)
        ..answerCards(19)
        ..introductionState = (
          introduction: null,
          reason: NoIntroduction.waiting,
        );
      app = TasteApp(area);
      await app.pump(tester, name: TasteRoutes.deckName);

      await tester.tap(find.widgetWithText(AnswerButton, 'I like it'));
      await tester.pump();
      expect(find.byType(DeckAfterTwenty), findsOneWidget);
      expect(find.byType(SwipeDeck), findsNothing);

      await tester.pump(DeckAfterTwenty.wait);
      await tapText(tester, 'Sort more memes');
      expect(find.byType(SwipeDeck), findsOneWidget);

      await turnsUp(tester, tasteIntroduction());
      expect(find.text('We found somebody'), findsOneWidget);
    },
  );

  testWidgets(
    'SwipeDeck reports not busy after removal, leaving, undo, cancelled '
    'drag, reduced motion, and card replacement',
    (tester) async {
      // Leaving the page while a card flies does not throw or touch disposed state.
      await open(tester);
      await tester.tap(find.widgetWithText(AnswerButton, 'I like it'));
      await tester.pump();
      await app.goAway(tester);
      expect(tester.takeException(), isNull);

      final repo = FakeTasteRepository(tasteMember(), cards: 5);
      final deckKey = GlobalKey<SwipeDeckState>();
      var deck = TasteDeck(cards: repo.cards, answers: const {});
      var busy = false;
      var show = true;
      var reduced = false;
      late StateSetter setHostState;

      await tester.pumpWidget(const SizedBox());
      await tester.pumpWidget(
        ProviderScope(
          overrides: [
            ...tasteOverrides(repo),
            tastePictureCheckProvider.overrideWithValue((_) async {}),
          ],
          child: MaterialApp(
            theme: AppTheme.forLook(RelayLook.fresh),
            localizationsDelegates: AppLocalizations.localizationsDelegates,
            supportedLocales: AppLocalizations.supportedLocales,
            home: StatefulBuilder(
              builder: (context, setState) {
                setHostState = setState;
                return MediaQuery(
                  data: MediaQuery.of(context)
                      .copyWith(disableAnimations: reduced),
                  child: Scaffold(
                    body: Consumer(
                      builder: (context, ref, _) {
                        for (final card in deck.cards) {
                          ref.watch(tastePictureProvider(card.picture));
                        }
                        if (!show) return const SizedBox.shrink();
                        return SwipeDeck(
                          key: deckKey,
                          read: () => deck,
                          onBusy: (value) => setHostState(() => busy = value),
                          onAnswer: (answer) {
                            final step = TasteCardAnswer(
                              cardId: deck.current!.id,
                              answer: answer,
                            );
                            deck = deck.copyWith(
                              answers: {...deck.answers, step.cardId: step},
                              last: () => step,
                            );
                          },
                          onUndo: () {
                            final last = deck.last;
                            if (last == null) return null;
                            deck = deck.copyWith(
                              answers: {
                                ...deck.answers,
                                last.cardId: TasteCardAnswer(
                                  cardId: last.cardId,
                                  answer: TasteAnswer.none,
                                ),
                              },
                              last: () => null,
                            );
                            return last.answer;
                          },
                          onFinished: () {},
                          onShowSkipped: () {},
                        );
                      },
                    ),
                  ),
                );
              },
            ),
          ),
        ),
      );
      await tester.pumpAndSettle();

      // Removed while a card flies -> reports not busy without throwing.
      deckKey.currentState!.answer(TasteAnswer.like);
      await tester.pump();
      expect(busy, isTrue);
      setHostState(() => show = false);
      await tester.pump();
      expect(busy, isFalse);
      expect(tester.takeException(), isNull);

      // Re-mount for remaining transitions.
      setHostState(() {
        deck = TasteDeck(cards: repo.cards, answers: const {});
        show = true;
      });
      await tester.pumpAndSettle();

      // Undo while flying -> settles and reports not busy.
      deckKey.currentState!.answer(TasteAnswer.like);
      await tester.pump();
      expect(busy, isTrue);
      deckKey.currentState!.undo();
      await tester.pumpAndSettle();
      expect(busy, isFalse);

      // Cancelled drag -> settles and reports not busy.
      final cancel = await tester.startGesture(
        tester.getCenter(find.byType(SwipeDeck)),
      );
      await cancel.moveBy(const Offset(24, 0));
      await cancel.moveBy(const Offset(40, 0));
      await tester.pump();
      expect(busy, isTrue);
      await cancel.up();
      await tester.pumpAndSettle();
      expect(busy, isFalse);

      // Reduced motion -> reports not busy after fade completes.
      setHostState(() => reduced = true);
      await tester.pump();
      deckKey.currentState!.answer(TasteAnswer.like);
      await tester.pump();
      expect(busy, isTrue);
      await tester.pumpAndSettle();
      expect(busy, isFalse);

      // Card replaced during its flight -> still reports not busy.
      await tester.pump(RelayMotion.medium);
      setHostState(() => reduced = false);
      await tester.pump();
      deckKey.currentState!.answer(TasteAnswer.like);
      await tester.pump();
      expect(busy, isTrue);
      setHostState(() {
        deck = TasteDeck(
          cards: const [
            TasteCard(
              id: 'card-replacement',
              position: 1,
              description: 'Replacement',
              picture: 'hash-1',
            ),
          ],
          answers: const {},
        );
      });
      await tester.pumpAndSettle();
      expect(busy, isFalse);
      expect(tester.takeException(), isNull);
    },
  );
}
