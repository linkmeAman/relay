import 'dart:async';

import 'package:flutter/semantics.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:relay/core/errors/relay_failure.dart';
import 'package:relay/core/ui/components/relay_button.dart';
import 'package:relay/core/ui/tokens/relay_spacing.dart';
import 'package:relay/features/taste/domain/taste_models.dart';
import 'package:relay/features/taste/presentation/taste_routes.dart';
import 'package:relay/features/taste/presentation/widgets/answer_buttons.dart';
import 'package:relay/features/taste/presentation/widgets/answer_progress.dart';
import 'package:relay/features/taste/presentation/widgets/deck_notes.dart';
import 'package:relay/features/taste/presentation/widgets/introduction_watch.dart';
import 'package:relay/features/taste/presentation/widgets/swipe_deck.dart';
import 'package:relay/features/taste/presentation/widgets/taste_chip.dart';
import 'package:relay/features/taste/presentation/widgets/taste_picture.dart';

import '../../../core/ui/goldens/golden_harness.dart';
import '../../../support/one_page.dart';
import '../../../support/taste_app.dart';

const _network = RelayFailure(RelayErrorCode.network);

void main() {
  setUpAll(loadGoldenFonts);

  late FakeTasteRepository area;
  late TasteApp app;

  Future<void> open(
    WidgetTester tester, {
    int cards = 5,
    int answered = 0,
    bool settle = true,
    void Function(FakeTasteRepository area)? prepare,
    bool stillness = false,
  }) async {
    area = FakeTasteRepository(tasteMember(), cards: cards)
      ..answerCards(answered);
    prepare?.call(area);
    app = TasteApp(area);
    await app.pump(
      tester,
      name: TasteRoutes.deckName,
      settle: settle,
      stillness: stillness,
    );
  }

  bool enabled(WidgetTester tester, String label) => switch (tester.widget(
    find
        .ancestor(
          of: find.text(label),
          matching: find.byWidgetPredicate(
            (widget) => widget is RelayButton || widget is AnswerButton,
          ),
        )
        .first,
  )) {
    RelayButton(:final onPressed) => onPressed != null,
    AnswerButton(:final onPressed) => onPressed != null,
    _ => false,
  };

  testWidgets('loading, an error with Retry, no cards', (tester) async {
    final gate = Completer<void>();
    await open(
      tester,
      cards: 0,
      settle: false,
      prepare: (area) => area
        ..gates['deck'] = gate
        ..failures['deck'] = _network,
    );
    await tester.pump();
    await tester.pump();
    expect(find.text('Loading Memes'), findsOneWidget);
    gate.complete();
    await tester.pumpAndSettle();
    expect(find.textContaining('Cannot reach the server'), findsOneWidget);
    area.failures.clear();
    await tapText(tester, 'Retry');
    expect(find.text('There are no cards yet.'), findsOneWidget);
  });

  testWidgets('buttons, a swipe, a word and undo', (tester) async {
    await open(tester);
    expect(find.text('Sort memes'), findsOneWidget);
    expect(find.text('1 of 5'), findsOneWidget);
    expect(find.text('20 more, then we look for somebody'), findsOneWidget);
    expect(enabled(tester, 'Undo'), isFalse);
    expect(enabled(tester, 'Skip'), isTrue);
    final undoRect = tester.getRect(find.widgetWithText(RelayButton, 'Undo'));
    final skipRect = tester.getRect(find.widgetWithText(RelayButton, 'Skip'));
    expect(undoRect.left, lessThan(skipRect.left));
    expect(undoRect.height, skipRect.height);

    await tapText(tester, 'I like it');
    expect(find.text('2 of 5'), findsOneWidget);
    expect(find.text('19 more, then we look for somebody'), findsOneWidget);
    await tapText(tester, 'So me');
    expect(area.kept['card-1']!.tone, TasteTone.soMe);

    await tester.drag(find.byType(SwipeDeck), const Offset(-400, 0));
    await tester.pumpAndSettle();
    expect(find.text('Not for you. Noted.'), findsOneWidget);
    await tester.drag(find.byType(SwipeDeck), const Offset(400, 0));
    await tester.pumpAndSettle();
    expect(area.kept['card-3']!.answer, TasteAnswer.like);
    await tapText(tester, 'Skip');
    expect(
      find.text('17 more, then we look for somebody'),
      findsOneWidget,
      reason: 'a skip is none',
    );

    await tapText(tester, 'Undo');
    expect(find.text('4 of 5'), findsOneWidget);
    expect(find.textContaining('Taken back'), findsOneWidget);
    expect(area.kept['card-4']!.answer, TasteAnswer.none);
    expect(enabled(tester, 'Undo'), isFalse);
  });

  testWidgets('a short or upright drag is no answer', (tester) async {
    await open(tester);
    await tester.drag(find.byType(SwipeDeck), const Offset(60, 0));
    await tester.pumpAndSettle();
    await tester.drag(find.byType(SwipeDeck), const Offset(20, 300));
    await tester.pumpAndSettle();
    expect(find.text('1 of 5'), findsOneWidget);
    expect(area.called('answer'), isEmpty);
  });

  testWidgets('a double tap answers one card', (tester) async {
    await open(tester);
    final like = find.widgetWithText(AnswerButton, 'I like it');
    await tester.tap(like);
    await tester.pump(const Duration(milliseconds: 50));
    await tester.tap(like);
    await tester.pumpAndSettle();
    expect(area.kept, hasLength(1));
  });

  testWidgets('the last card leads to the own counts, but not a like', (
    tester,
  ) async {
    await open(tester, answered: 4);
    await tapText(tester, 'I like it');
    expect(app.location, '/memes/cards', reason: 'there is time for a word');
    expect(find.text('That was the last card.'), findsOneWidget);
    await tapText(tester, 'Undo');
    await tapText(tester, 'Not for me');
    expect(app.location, '/memes/yours');
    app.router.goNamed(TasteRoutes.deckName);
    await tester.pumpAndSettle();
    await tapText(tester, 'See your taste');
    expect(app.location, '/memes/yours');
  });

  testWidgets('skipped cards are offered again, also after returning', (
    tester,
  ) async {
    await open(tester, cards: 3);
    for (var i = 0; i < 3; i += 1) {
      await tapText(tester, 'Skip');
    }
    expect(app.location, '/memes/cards', reason: 'there is more to do here');
    expect(find.text('Show skipped memes again'), findsOneWidget);
    expect(find.text('See your taste'), findsOneWidget);
    await app.goAway(tester);
    await app.comeBack(tester, name: TasteRoutes.deckName);
    await tapText(tester, 'Show skipped memes again');
    expect(find.text('1 of 3'), findsOneWidget);
    for (var i = 0; i < 3; i += 1) {
      await tapText(tester, 'Not for me');
    }
    expect(app.location, '/memes/yours');
    app.router.goNamed(TasteRoutes.deckName);
    await tester.pumpAndSettle();
    expect(find.text('Show skipped memes again'), findsNothing);
  });

  testWidgets('a double tap on the last card does not bring the skipped ones '
      'back', (tester) async {
    await open(tester, cards: 2);
    await tapText(tester, 'Skip');
    final button = tester.getCenter(find.text('Not for me'));
    await tester.tapAt(button);
    await tester.pump(const Duration(milliseconds: 50));
    for (final text in ['Show skipped memes again', 'See your taste']) {
      await tester.tap(find.text(text));
      await tester.pump();
    }
    await tester.pumpAndSettle();
    expect(app.location, '/memes/cards');
    expect(area.kept['card-1']!.answer, TasteAnswer.skip);
  });

  testWidgets('answers that were not saved are there after going away', (
    tester,
  ) async {
    await open(tester);
    area.failures['answer'] = const RelayFailure(RelayErrorCode.storage);
    await tapText(tester, 'I like it');
    await app.goAway(tester);
    await app.comeBack(tester, name: TasteRoutes.deckName);
    expect(find.text('2 of 5'), findsOneWidget);
    expect(find.text('19 more, then we look for somebody'), findsOneWidget);
    area.failures.clear();
    await tester.tap(find.byTooltip('Not saved yet. Try again'));
    await tester.pumpAndSettle();
    expect(area.kept, contains('card-1'));
    expect(find.byTooltip('Not saved yet. Try again'), findsNothing);
  });

  testWidgets('at most three pictures load ahead', (tester) async {
    await open(tester, cards: 9);
    expect(area.called('picture').toSet(), {
      for (var i = 1; i <= 4; i += 1) 'picture hash-$i',
    });
    await tapText(tester, 'Skip');
    expect(area.called('picture').last, 'picture hash-5');
    expect(area.called('picture'), hasLength(5));
  });

  testWidgets('a picture that fails can be tried again or skipped', (
    tester,
  ) async {
    await open(tester, prepare: (area) => area.failures['picture'] = _network);
    expect(find.textContaining('did not load').first, findsOneWidget);
    expect(enabled(tester, 'I like it'), isFalse);
    expect(enabled(tester, 'Not for me'), isFalse);
    await tester.drag(find.byType(SwipeDeck), const Offset(400, 0));
    await tester.pumpAndSettle();
    expect(area.called('answer'), isEmpty, reason: 'nobody saw the picture');
    await tapText(tester, 'Skip');
    expect(find.text('2 of 5'), findsOneWidget);

    area.failures.clear();
    await tapText(tester, 'Try again');
    expect(enabled(tester, 'I like it'), isTrue);
  });

  testWidgets('an answer that waits too long says so and can be sent', (
    tester,
  ) async {
    await open(tester);
    const send = 'Not saved yet. Try again';
    area.unsent.add(true);
    await tester.pump(const Duration(seconds: 1));
    expect(find.byTooltip(send), findsNothing);
    await tester.pump(const Duration(seconds: 3));
    expect(find.text('Your last answers are not saved yet.'), findsOneWidget);
    area.failures['flush'] = _network;
    await tester.tap(find.byTooltip(send));
    await tester.pumpAndSettle();
    expect(find.textContaining('Cannot reach the server'), findsOneWidget);
    area.unsent.add(false);
    await tester.pumpAndSettle();
    expect(find.byTooltip(send), findsNothing);
  });

  testWidgets('left on another phone: the way in, not a dead deck', (
    tester,
  ) async {
    await open(
      tester,
      prepare: (area) =>
          area
            ..failures['answer'] = const RelayFailure(RelayErrorCode.notFound),
    );
    area.current = const TasteNewcomer(newest: 'm-1');
    await tapText(tester, 'I like it');
    expect(find.text('See how it works'), findsOneWidget);
    expect(find.byType(SwipeDeck), findsNothing);
  });

  testWidgets('another account sees its own deck', (tester) async {
    await open(tester);
    await tapText(tester, 'I like it');
    app.changeAccount(FakeTasteRepository(tasteMember(), cards: 3));
    await tester.pumpAndSettle();
    expect(find.text('1 of 3'), findsOneWidget);
    expect(find.textContaining('You liked it'), findsNothing);
  });

  testWidgets('a screen reader hears the picture and can answer', (
    tester,
  ) async {
    final semantics = tester.ensureSemantics();
    await open(tester);
    final picture = find.bySemanticsLabel(RegExp('^Picture: '));
    final card = tester.getSemantics(picture);
    expect(card.label, 'Picture: Meme 1');
    expect(card.value, 'Card 1 of 5');
    expect(
      find.bySemanticsLabel('20 more, then we look for somebody'),
      findsOneWidget,
    );
    void act(String label) => tester.binding.performSemanticsAction(
      SemanticsActionEvent(
        type: SemanticsAction.customAction,
        nodeId: tester.getSemantics(picture).id,
        viewId: tester.view.viewId,
        arguments: CustomSemanticsAction.getIdentifier(
          CustomSemanticsAction(label: label),
        ),
      ),
    );
    act('Not for me');
    await tester.pumpAndSettle();
    expect(area.kept['card-1']!.answer, TasteAnswer.pass);
    act('Undo');
    await tester.pumpAndSettle();
    act('I like it');
    await tester.pumpAndSettle();
    expect(area.kept['card-1']!.answer, TasteAnswer.like);
    act('Skip');
    await tester.pumpAndSettle();
    expect(area.kept['card-2']!.answer, TasteAnswer.skip);
    semantics.dispose();
  });

  testWidgets('the keyboard reaches and presses the buttons', (tester) async {
    await open(tester);
    final like = find.widgetWithText(AnswerButton, 'I like it');
    bool focused() {
      final focus = FocusManager.instance.primaryFocus?.context;
      return focus != null &&
          find
              .descendant(of: like, matching: find.byWidget(focus.widget))
              .evaluate()
              .isNotEmpty;
    }

    for (var i = 0; i < 12 && !focused(); i += 1) {
      await tester.sendKeyEvent(LogicalKeyboardKey.tab);
      await tester.pump();
    }
    expect(focused(), isTrue);
    await tester.sendKeyEvent(LogicalKeyboardKey.enter);
    await tester.pumpAndSettle();
    expect(area.kept['card-1']!.answer, TasteAnswer.like);
  });

  testWidgets('with less motion a card fades where it is', (tester) async {
    await open(tester, stillness: true);
    final place = tester.getCenter(find.byType(CardFace).last);
    await tester.tap(find.widgetWithText(AnswerButton, 'I like it'));
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 75));
    final leaving = find.descendant(
      of: find.byKey(const ValueKey('leaving-card-1')),
      matching: find.byType(CardFace),
    );
    expect(tester.getCenter(leaving), place);
    await tester.pumpAndSettle();
    expect(find.text('2 of 5'), findsOneWidget);
  });

  testWidgets('the hint, chips and notes keep their place without jumping', (
    tester,
  ) async {
    await open(tester);
    final topCard = find.byKey(const ValueKey('top-card'));
    final initialCardRect = tester.getRect(topCard);
    final hintDy = tester
        .getTopLeft(
          find.text(
            "Right: I like it. Left: not for me. Skip if you can't decide.",
          ),
        )
        .dy;

    await tapText(tester, 'I like it');
    expect(
      tester
          .getTopLeft(
            find.text('You liked it. Add a word if you want, or just go on.'),
          )
          .dy,
      hintDy,
    );
    expect(tester.getRect(topCard), initialCardRect);

    await tapText(tester, 'Not for me');
    expect(tester.getTopLeft(find.text('Not for you. Noted.')).dy, hintDy);
    expect(tester.getRect(topCard), initialCardRect);

    await tapText(tester, 'Skip');
    expect(
      tester.getTopLeft(find.text('Skipped. That is not an answer.')).dy,
      hintDy,
    );
    expect(tester.getRect(topCard), initialCardRect);

    await tapText(tester, 'Undo');
    expect(
      tester.getTopLeft(find.text('Taken back. Answer this card again.')).dy,
      hintDy,
    );
    expect(tester.getRect(topCard), initialCardRect);
  });

  testWidgets('word chips stand in one line and scroll sideways when narrow', (
    tester,
  ) async {
    usePhone(tester, const Size(320, 568));
    area = FakeTasteRepository(tasteMember(), cards: 5);
    app = TasteApp(area);
    await app.pump(tester, name: TasteRoutes.deckName, textScale: 1.5);
    await tapText(tester, 'I like it');
    final chips = [
      for (final word in [
        'So me',
        'Dark but funny',
        'Sending this to a friend',
      ])
        tester.getRect(
          find.widgetWithText(TasteChip, word, skipOffstage: false),
        ),
    ];
    expect(chips[1].top, chips[0].top);
    expect(chips[2].top, chips[0].top);
    expect(
      find.descendant(
        of: find.byType(Scrollable),
        matching: find.widgetWithText(
          TasteChip,
          'Sending this to a friend',
          skipOffstage: false,
        ),
      ),
      findsOneWidget,
    );
  });

  testWidgets('title is always Sort memes and position hides without room', (
    tester,
  ) async {
    usePhone(tester, const Size(360, 640));
    await open(tester, cards: 40);
    expect(find.text('Sort memes'), findsOneWidget);
    expect(find.text('1 of 40'), findsOneWidget);

    await tester.pumpWidget(const SizedBox());
    usePhone(tester, const Size(360, 640));
    area = FakeTasteRepository(tasteMember(), cards: 40);
    app = TasteApp(area);
    await app.pump(tester, name: TasteRoutes.deckName, textScale: 2);
    expect(find.text('Sort memes'), findsOneWidget);
    expect(find.text('1 of 40'), findsNothing);
    expect(find.byTooltip('Undo'), findsOneWidget);
    expect(find.byTooltip('Skip'), findsOneWidget);
  });

  for (final introductions in [true, false]) {
    testWidgets(
      'twentieth answer is announced once as a whole, introductions $introductions',
      (tester) async {
        final semantics = tester.ensureSemantics();
        area =
            FakeTasteRepository(
                tasteMember(introductions: introductions),
                cards: 25,
              )
              ..answerCards(19)
              ..introductionState = (
                introduction: null,
                reason: introductions
                    ? NoIntroduction.waiting
                    : NoIntroduction.switchedOff,
              );
        app = TasteApp(area);
        await app.pump(tester, name: TasteRoutes.deckName);
        await tapText(tester, 'I like it');

        final heading = introductions
            ? 'Done. Now we look for somebody'
            : 'Done sorting';
        expect(find.byType(DeckAfterTwenty), findsOneWidget);
        expect(find.text(heading), findsOneWidget);
        final node = tester.getSemantics(find.text(heading));
        expect(node.flagsCollection.isLiveRegion, isTrue);
        expect(node.flagsCollection.isHeader, isTrue);
        expect(node.label, contains(heading));
        if (introductions) {
          expect(node.label, contains('What happens next'));
          expect(
            node.label,
            contains(
              "We look for somebody who laughs at the same things. It can take a while, and we can't promise it.",
            ),
          );
          expect(
            node.label,
            contains(
              'You see them here in Memes, with the memes you both like.',
            ),
          );
          expect(node.label, contains('If you both say yes, a chat opens.'));
          expect(
            tester.getSemantics(find.text('What happens next')).id,
            node.id,
          );
        } else {
          expect(
            node.label,
            contains(
              'Introductions are off. You can switch them on in the Memes settings.',
            ),
          );
        }
        tester.takeAnnouncements();

        await tester.pump(DeckAfterTwenty.wait);
        await tapText(tester, 'Sort more memes');
        expect(find.byType(DeckAfterTwenty), findsNothing);
        expect(find.text('21 of 25'), findsOneWidget);
        expect(enabled(tester, 'Undo'), isTrue);
        await tapText(tester, 'So me');
        expect(area.kept['card-20']!.tone, TasteTone.soMe);

        await tapText(tester, 'Undo');
        expect(area.kept['card-20']!.answer, TasteAnswer.none);
        if (introductions) {
          expect(
            find.text('1 more, then we look for somebody'),
            findsOneWidget,
          );
        }

        await tapText(tester, 'I like it');
        expect(
          find.byType(DeckAfterTwenty),
          findsNothing,
          reason: 'once per visit',
        );
        expect(tester.takeAnnouncements(), isEmpty);

        await tapText(tester, 'Skip');
        expect(area.kept['card-21']!.answer, TasteAnswer.skip);
        expect(tester.takeException(), isNull);
        semantics.dispose();
      },
    );
  }

  testWidgets('after-20 page guards against double tap and held finger, '
      'looking normal meanwhile', (tester) async {
    area = FakeTasteRepository(tasteMember(), cards: 25)
      ..answerCards(19)
      ..introductionState = (
        introduction: null,
        reason: NoIntroduction.waiting,
      );
    app = TasteApp(area);
    await app.pump(tester, name: TasteRoutes.deckName);

    final like = find.widgetWithText(AnswerButton, 'I like it');
    await tester.tap(like);
    await tester.pump(const Duration(milliseconds: 50));
    expect(find.byType(DeckAfterTwenty), findsOneWidget);
    for (final label in ['Back to Memes', 'Sort more memes']) {
      final button = tester.widget<RelayButton>(
        find.widgetWithText(RelayButton, label),
      );
      expect(button.onPressed, isNotNull, reason: 'looks normal meanwhile');
    }
    // Double tap before 700 ms does not dismiss.
    await tester.tap(find.text('Sort more memes'));
    await tester.pumpAndSettle();
    expect(find.byType(DeckAfterTwenty), findsOneWidget);

    // Held finger pressed before 700 ms and lifted after 700 ms does not act.
    final hold = await tester.startGesture(
      tester.getCenter(find.text('Sort more memes')),
    );
    await tester.pump(DeckAfterTwenty.wait);
    await hold.up();
    await tester.pumpAndSettle();
    expect(find.byType(DeckAfterTwenty), findsOneWidget);

    // Normal tap afterwards dismisses.
    await tapText(tester, 'Sort more memes');
    expect(find.byType(DeckAfterTwenty), findsNothing);
  });

  testWidgets(
    'double tap at I like it position does not dismiss after-20 page',
    (tester) async {
      usePhone(tester, const Size(360, 640));
      area = FakeTasteRepository(tasteMember(), cards: 25)
        ..answerCards(19)
        ..introductionState = (
          introduction: null,
          reason: NoIntroduction.waiting,
        );
      app = TasteApp(area);
      await app.pump(tester, name: TasteRoutes.deckName);

      final likeAt = tester.getCenter(
        find.widgetWithText(AnswerButton, 'I like it'),
      );
      await tester.tapAt(likeAt);
      await tester.pump(const Duration(milliseconds: 50));
      await tester.tapAt(likeAt);
      await tester.pumpAndSettle();
      expect(find.byType(DeckAfterTwenty), findsOneWidget);
      expect(app.location, '/memes/cards');
    },
  );

  testWidgets(
    'after-20 buttons stay inactive while a finger stays on the answer '
    'position past 700 ms, then a normal tap works',
    (tester) async {
      area = FakeTasteRepository(tasteMember(), cards: 25)
        ..answerCards(19)
        ..introductionState = (
          introduction: null,
          reason: NoIntroduction.waiting,
        );
      app = TasteApp(area);
      await app.pump(tester, name: TasteRoutes.deckName);

      final likeAt = tester.getCenter(
        find.widgetWithText(AnswerButton, 'I like it'),
      );
      await tester.tapAt(likeAt);
      await tester.pump();
      final held = await tester.startGesture(likeAt);
      await tester.pump(
        DeckAfterTwenty.wait + const Duration(milliseconds: 100),
      );
      expect(find.byType(DeckAfterTwenty), findsOneWidget);
      await tester.tap(find.text('Back to Memes'));
      await tester.tap(find.text('Sort more memes'));
      await tester.pumpAndSettle();
      expect(find.byType(DeckAfterTwenty), findsOneWidget);
      expect(app.location, '/memes/cards');

      await held.up();
      await tester.pumpAndSettle();
      expect(find.byType(DeckAfterTwenty), findsOneWidget);

      await tapText(tester, 'Sort more memes');
      expect(find.byType(DeckAfterTwenty), findsNothing);
    },
  );

  testWidgets('after-20 page waits until a held second finger is up', (
    tester,
  ) async {
    area = FakeTasteRepository(tasteMember(), cards: 25)
      ..answerCards(19)
      ..introductionState = (
        introduction: null,
        reason: NoIntroduction.waiting,
      );
    app = TasteApp(area);
    await app.pump(tester, name: TasteRoutes.deckName);

    final otherFinger = await tester.startGesture(const Offset(10, 100));
    await tester.tap(find.widgetWithText(AnswerButton, 'I like it'));
    await tester.pumpAndSettle();
    await tester.pump(DeckAfterTwenty.wait);
    await tester.tap(find.text('Sort more memes'));
    await tester.pumpAndSettle();
    expect(find.byType(DeckAfterTwenty), findsOneWidget);

    await otherFinger.up();
    await tester.pumpAndSettle();
    await tapText(tester, 'Sort more memes');
    expect(find.byType(DeckAfterTwenty), findsNothing);
  });

  testWidgets('twentieth answer buttons navigate to Memes or previous page', (
    tester,
  ) async {
    area = FakeTasteRepository(tasteMember(), cards: 25)
      ..answerCards(19)
      ..introductionState = (
        introduction: null,
        reason: NoIntroduction.waiting,
      );
    app = TasteApp(area);
    await app.pump(tester, name: TasteRoutes.hubName);
    await tapText(tester, 'Sort memes');
    expect(app.location, '/memes/cards');
    await tapText(tester, 'Not for me');
    expect(find.byType(DeckAfterTwenty), findsOneWidget);

    await tester.binding.handlePopRoute();
    await tester.pumpAndSettle();
    expect(app.location, '/memes');

    await tapText(tester, 'Sort memes');
    expect(find.byType(DeckAfterTwenty), findsNothing);
  });

  testWidgets('Back to Memes button returns to the hub', (tester) async {
    area = FakeTasteRepository(tasteMember(), cards: 25)
      ..answerCards(19)
      ..introductionState = (
        introduction: null,
        reason: NoIntroduction.waiting,
      );
    app = TasteApp(area);
    await app.pump(tester, name: TasteRoutes.deckName);
    await tapText(tester, 'Not for me');
    await tester.pump(DeckAfterTwenty.wait);
    await tapText(tester, 'Back to Memes');
    expect(app.location, '/memes');
  });

  testWidgets('twentieth answer with introductions off follows switching on', (
    tester,
  ) async {
    area = FakeTasteRepository(tasteMember(introductions: false), cards: 25)
      ..answerCards(19)
      ..introductionState = (
        introduction: null,
        reason: NoIntroduction.switchedOff,
      );
    app = TasteApp(area);
    await app.pump(tester, name: TasteRoutes.deckName);
    expect(find.text('Introductions are off'), findsOneWidget);
    await tapText(tester, 'I like it');
    expect(find.text('Done sorting'), findsOneWidget);
    expect(find.textContaining('Introductions are off'), findsOneWidget);
    expect(find.textContaining('Now we look'), findsNothing);
    await tester.pump(DeckAfterTwenty.wait);
    await expectOnePage(
      tester,
      app.router,
      find.text('Open Memes settings'),
      '/memes/settings',
    );
    await tapText(tester, 'Open Memes settings');
    expect(app.location, '/memes/settings');

    area.introductionState = (
      introduction: null,
      reason: NoIntroduction.waiting,
    );
    await tapText(tester, 'Introduce me to other people.');
    app.router.pop();
    await tester.pumpAndSettle();
    expect(find.text('Done. Now we look for somebody'), findsOneWidget);
    expect(find.text('What happens next'), findsOneWidget);
    expect(find.text('Back to Memes'), findsOneWidget);
  });

  testWidgets('after-20 page says only what is known while loading, failed, '
      'or unsaved', (tester) async {
    final gate = Completer<void>();
    area = FakeTasteRepository(tasteMember(), cards: 25)
      ..answerCards(19)
      ..gates['introduction'] = gate
      ..failures['introduction'] = _network;
    app = TasteApp(area);
    await app.pump(tester, name: TasteRoutes.deckName, settle: false);
    await tester.pump();
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 50));
    await tester.tap(find.widgetWithText(AnswerButton, 'I like it'));
    await tester.pumpAndSettle();
    expect(find.text('Done sorting'), findsOneWidget);
    expect(find.text('You have enough answers.'), findsOneWidget);
    expect(find.text('Back to Memes'), findsOneWidget);
    expect(find.text('Sort more memes'), findsOneWidget);

    gate.complete();
    await tester.pumpAndSettle();
    expect(find.text('Done sorting'), findsOneWidget);
    expect(find.text('You have enough answers.'), findsOneWidget);

    // Unsaved answers show the unsaved notice and action on this page.
    await tester.pumpWidget(const SizedBox());
    area = FakeTasteRepository(tasteMember(), cards: 25)
      ..answerCards(19)
      ..introductionState = (introduction: null, reason: NoIntroduction.waiting)
      ..failures['answer'] = const RelayFailure(RelayErrorCode.storage);
    app = TasteApp(area);
    await app.pump(tester, name: TasteRoutes.deckName);
    await tapText(tester, 'I like it');
    expect(find.text('Done sorting'), findsOneWidget);
    expect(find.text('Your last answers are not saved yet.'), findsOneWidget);
    expect(find.text('Not saved yet. Try again'), findsOneWidget);
    expect(find.text('Done. Now we look for somebody'), findsNothing);

    area.failures.clear();
    await tapText(tester, 'Not saved yet. Try again');
    expect(find.text('Done. Now we look for somebody'), findsOneWidget);

    area.unsent.add(true);
    await tester.pump(const Duration(seconds: 4));
    await tester.pumpAndSettle();
    expect(find.text('Done sorting'), findsOneWidget);
    expect(find.text('Your last answers are not saved yet.'), findsOneWidget);
    expect(find.text('Not saved yet. Try again'), findsOneWidget);
    area.unsent.add(false);
    await tester.pumpAndSettle();
    expect(find.text('Done. Now we look for somebody'), findsOneWidget);
  });

  testWidgets(
    'news arriving while after-20 page has unsaved answers shows banner '
    'and keeps it after Sort more memes until opened',
    (tester) async {
      area = FakeTasteRepository(tasteMember(), cards: 25)
        ..answerCards(19)
        ..introductionState = (
          introduction: null,
          reason: NoIntroduction.waiting,
        )
        ..failures['answer'] = const RelayFailure(RelayErrorCode.storage);
      app = TasteApp(area);
      await app.pump(tester, name: TasteRoutes.deckName);
      await tapText(tester, 'I like it');
      expect(find.byType(DeckAfterTwenty), findsOneWidget);
      expect(find.text('Your last answers are not saved yet.'), findsOneWidget);

      area.introductionState = (
        introduction: tasteIntroduction(),
        reason: null,
      );
      await tester.pump(IntroductionWatch.every);
      await tester.pumpAndSettle();
      expect(find.text('We found somebody'), findsOneWidget);
      expect(find.text('See'), findsOneWidget);

      await tapText(tester, 'Sort more memes');
      expect(find.byType(DeckAfterTwenty), findsNothing);
      expect(find.text('We found somebody'), findsOneWidget);
      expect(find.text('See'), findsOneWidget);

      await tapText(tester, 'See');
      expect(app.location, '/memes/introduction');
      app.router.pop();
      await tester.pumpAndSettle();
      expect(find.text('We found somebody'), findsNothing);
      expect(find.text('See'), findsNothing);
    },
  );

  testWidgets('paused or already found or matched does not say we look, and '
      'updates quietly while open', (tester) async {
    area = FakeTasteRepository(tasteMember(paused: true), cards: 25)
      ..answerCards(19)
      ..introductionState = (
        introduction: null,
        reason: NoIntroduction.switchedOff,
      );
    app = TasteApp(area);
    await app.pump(tester, name: TasteRoutes.deckName);
    expect(find.text('You are paused'), findsOneWidget);
    await tapText(tester, 'I like it');
    expect(find.byType(DeckAfterTwenty), findsNothing);
    expect(find.text('You are paused'), findsOneWidget);

    // Found before reaching 20.
    await tester.pumpWidget(const SizedBox());
    area = FakeTasteRepository(tasteMember(), cards: 25)
      ..answerCards(19)
      ..introductionState = (introduction: tasteIntroduction(), reason: null);
    app = TasteApp(area);
    await app.pump(tester, name: TasteRoutes.deckName);
    await tapText(tester, 'I like it');
    expect(find.text('We found somebody'), findsOneWidget);
    expect(find.text('See'), findsNothing);
    expect(find.text('Meet Mango'), findsOneWidget);
    expect(find.text('Sort more memes'), findsOneWidget);
    await tester.pump(DeckAfterTwenty.wait);
    await tapText(tester, 'Meet Mango');
    expect(app.location, '/memes/introduction');

    // Matched before reaching 20.
    await tester.pumpWidget(const SizedBox());
    area = FakeTasteRepository(tasteMember(), cards: 25)
      ..answerCards(19)
      ..introductionState = (
        introduction: tasteIntroduction(
          reply: IntroductionReply.interested,
          conversationId: 'c-9',
        ),
        reason: null,
      );
    app = TasteApp(area);
    await app.pump(tester, name: TasteRoutes.deckName);
    await tapText(tester, 'I like it');
    expect(find.text('You and Mango both said yes'), findsOneWidget);
    expect(find.text('Open the chat'), findsOneWidget);
    expect(find.text('Sort more memes'), findsOneWidget);
    await tester.pump(DeckAfterTwenty.wait);
    await tapText(tester, 'Open the chat');
    expect(app.opened, ['c-9']);

    // Quiet reading turns up somebody while the after-20 page is open.
    await tester.pumpWidget(const SizedBox());
    area = FakeTasteRepository(tasteMember(), cards: 25)
      ..answerCards(19)
      ..introductionState = (
        introduction: null,
        reason: NoIntroduction.waiting,
      );
    app = TasteApp(area);
    await app.pump(tester, name: TasteRoutes.deckName);
    await tapText(tester, 'I like it');
    expect(find.text('Done. Now we look for somebody'), findsOneWidget);
    area.introductionState = (introduction: tasteIntroduction(), reason: null);
    await tester.pump(IntroductionWatch.every);
    await tester.pumpAndSettle();
    expect(find.text('We found somebody'), findsOneWidget);
    expect(find.text('See'), findsNothing);
    expect(find.text('Meet Mango'), findsOneWidget);
  });

  testWidgets('connecting line in What happens next stays under the icons', (
    tester,
  ) async {
    area = FakeTasteRepository(tasteMember(), cards: 25)
      ..answerCards(19)
      ..introductionState = (
        introduction: null,
        reason: NoIntroduction.waiting,
      );
    app = TasteApp(area);
    await app.pump(tester, name: TasteRoutes.deckName);
    await tapText(tester, 'I like it');
    final iconX = tester.getCenter(find.byIcon(Icons.search_rounded)).dx;
    final dividers = find.descendant(
      of: find.byType(DeckAfterTwenty),
      matching: find.byType(VerticalDivider),
    );
    expect(dividers, findsWidgets);
    for (final element in dividers.evaluate()) {
      final rect = tester.getRect(
        find.byElementPredicate((candidate) => candidate == element),
      );
      expect(rect.center.dx, closeTo(iconX, 1));
    }
  });

  testWidgets('the card keeps its upper bound on a tall page', (tester) async {
    usePhone(tester, const Size(412, 915));
    area = FakeTasteRepository(tasteMember(), cards: 22)
      ..answerCards(19)
      ..introductionState = (
        introduction: null,
        reason: NoIntroduction.waiting,
      );
    app = TasteApp(area);
    await app.pump(tester, name: TasteRoutes.deckName);
    final top = find.byKey(const ValueKey('top-card'));
    final before = tester.getSize(top).height;
    expect(before, lessThan(650));
    expect(before, greaterThan(500));
    await tapText(tester, 'I like it');
    await tester.pump(DeckAfterTwenty.wait);
    await tapText(tester, 'Sort more memes');
    final after = tester.getSize(top).height;
    final progress = tester.getSize(find.byType(AnswerProgress));
    expect(after, lessThan(650));
    expect(after, greaterThan(500));
    expect(after, lessThanOrEqualTo(before));
    expect(
      after,
      greaterThanOrEqualTo(before - progress.height - RelaySpacing.sm),
    );
    expect(
      tester.getRect(top).bottom,
      lessThan(tester.getRect(find.byType(AnswerButtons)).top),
    );
    expect(tester.getRect(find.byType(AnswerButtons)).bottom, lessThan(915));
  });

  testWidgets('after the last card only what is true for this person', (
    tester,
  ) async {
    const next = 'When we find somebody, you see them in Memes.';
    for (final (member, introduction, says) in [
      (tasteMember(), null, true),
      (tasteMember(), tasteIntroduction(), false),
      (tasteMember(), tasteIntroduction(conversationId: 'c-9'), false),
      (tasteMember(paused: true), null, false),
      (tasteMember(introductions: false), null, false),
    ]) {
      await tester.pumpWidget(const SizedBox());
      area = FakeTasteRepository(member, cards: 21)
        ..answerCards(20)
        ..introductionState = (
          introduction: introduction,
          reason: introduction == null ? NoIntroduction.waiting : null,
        );
      app = TasteApp(area);
      await app.pump(tester, name: TasteRoutes.deckName);
      await tapText(tester, 'I like it');
      expect(find.text('That was the last card.'), findsOneWidget);
      expect(find.text(next), says ? findsOneWidget : findsNothing);
      expect(find.textContaining('go on sorting'), findsNothing);
      if (says) expect(find.text('You have enough answers.'), findsOneWidget);
    }
  });

  testWidgets(
    'the twentieth answer to the last card does not say "Go on if you like"',
    (tester) async {
      for (final answer in ['Not for me', 'I like it']) {
        await tester.pumpWidget(const SizedBox());
        area = FakeTasteRepository(tasteMember(), cards: 20)
          ..answerCards(19)
          ..introductionState = (
            introduction: null,
            reason: NoIntroduction.waiting,
          );
        app = TasteApp(area);
        await app.pump(tester, name: TasteRoutes.deckName);
        await tapText(tester, answer);
        expect(app.location, '/memes/cards', reason: 'it has news to tell');
        expect(find.byType(DeckAfterTwenty), findsOneWidget);
        await tester.pump(DeckAfterTwenty.wait);
        await tapText(tester, 'Sort more memes');
        expect(find.text('That was the last card.'), findsOneWidget);
        expect(find.textContaining('Go on if you like'), findsNothing);
        expect(find.text('You have enough answers.'), findsOneWidget);
        if (answer == 'I like it') {
          await tapText(tester, 'So me');
          expect(area.kept['card-20']!.tone, TasteTone.soMe);
        }
        await tapText(tester, 'See your taste');
        expect(app.location, '/memes/yours');
      }
    },
  );
}
