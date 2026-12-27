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
import 'package:relay/features/taste/presentation/widgets/swipe_deck.dart';
import 'package:relay/features/taste/presentation/widgets/taste_picture.dart';

import '../../../support/taste_app.dart';

const _network = RelayFailure(RelayErrorCode.network);

void main() {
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
    expect(find.text('Card 1 of 5'), findsOneWidget);
    expect(find.text('0 of 20'), findsOneWidget);
    expect(enabled(tester, 'Undo'), isFalse);
    await tapText(tester, 'I like it');
    expect(find.text('Card 2 of 5'), findsOneWidget);
    expect(find.text('1 of 20'), findsOneWidget);
    await tapText(tester, 'So me');
    expect(area.kept['card-1']!.tone, TasteTone.soMe);

    await tester.drag(find.byType(SwipeDeck), const Offset(-400, 0));
    await tester.pumpAndSettle();
    expect(find.text('Not for you. Noted.'), findsOneWidget);
    await tester.drag(find.byType(SwipeDeck), const Offset(400, 0));
    await tester.pumpAndSettle();
    expect(area.kept['card-3']!.answer, TasteAnswer.like);
    await tapText(tester, 'Skip');
    expect(find.text('3 of 20'), findsOneWidget, reason: 'a skip is none');

    await tapText(tester, 'Undo');
    expect(find.text('Card 4 of 5'), findsOneWidget);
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
    expect(find.text('Card 1 of 5'), findsOneWidget);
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
    expect(find.text('Card 1 of 3'), findsOneWidget);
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
    expect(find.text('Card 2 of 5'), findsOneWidget);
    expect(find.text('1 of 20'), findsOneWidget);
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
    expect(find.text('Card 2 of 5'), findsOneWidget);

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
    expect(find.text('Card 1 of 3'), findsOneWidget);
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
      find.bySemanticsLabel('0 of 20 answers until we can look for somebody'),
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
    expect(find.text('Card 2 of 5'), findsOneWidget);
  });
  for (final enabled in [true, false]) {
    testWidgets('twentieth answer is announced once, introductions $enabled', (
      tester,
    ) async {
      final semantics = tester.ensureSemantics();
      area = FakeTasteRepository(tasteMember(introductions: enabled), cards: 21)
        ..answerCards(19);
      app = TasteApp(area);
      await app.pump(tester, name: TasteRoutes.deckName, textScale: 2);
      await tapText(tester, 'I like it');
      final notice = enabled
          ? '20 answers done. We can now look for somebody. Go on, or go back to Memes.'
          : '20 answers done. Switch on introductions in the Memes settings to meet somebody.';
      expect(find.text(notice), findsOneWidget);
      // A new live region is what a screen reader speaks by itself.
      final live = isSemantics(label: notice, isLiveRegion: true);
      expect(tester.getSemantics(find.text(notice)), live);
      tester.takeAnnouncements();

      await tester.tap(find.byTooltip('Undo'));
      await tester.pumpAndSettle();
      expect(area.kept['card-20']!.answer, TasteAnswer.none);
      expect(find.text(notice), findsNothing);

      await tapText(tester, 'I like it');
      expect(area.kept['card-20']!.answer, TasteAnswer.like);
      expect(find.text(notice), findsOneWidget);
      expect(tester.getSemantics(find.text(notice)), isNot(live));
      expect(tester.takeAnnouncements(), isEmpty);

      await tester.tap(find.byTooltip('Skip'));
      await tester.pumpAndSettle();
      expect(find.text(notice), findsNothing);
      expect(tester.takeException(), isNull);
      semantics.dispose();
    });
  }

  testWidgets('the notice takes no more of a tall page than it needs', (
    tester,
  ) async {
    usePhone(tester, const Size(412, 915));
    area = FakeTasteRepository(tasteMember(), cards: 22)..answerCards(19);
    app = TasteApp(area);
    await app.pump(tester, name: TasteRoutes.deckName);
    final top = find.byKey(const ValueKey('top-card'));
    final before = tester.getSize(top).height;
    await tapText(tester, 'I like it');
    final notice = tester.getSize(find.textContaining('20 answers done.'));
    expect(
      tester.getSize(top).height,
      greaterThanOrEqualTo(before - notice.height - RelaySpacing.sm),
    );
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

  testWidgets('the twentieth answer to the last card does not say "go on"', (
    tester,
  ) async {
    await open(tester, cards: 20, answered: 19);
    await tapText(tester, 'Not for me');
    expect(app.location, '/memes/cards', reason: 'it has news to tell');
    expect(find.textContaining('Go on'), findsNothing);
    expect(find.text('You have enough answers.'), findsOneWidget);
  });
}
