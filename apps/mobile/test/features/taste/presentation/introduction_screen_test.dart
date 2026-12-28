import 'dart:async';

import 'package:flutter_test/flutter_test.dart';
import 'package:intl/date_symbol_data_local.dart';
import 'package:material_ui/material_ui.dart';
import 'package:relay/core/errors/relay_failure.dart';
import 'package:relay/core/ui/components/relay_button.dart';
import 'package:relay/core/ui/components/relay_choice.dart';
import 'package:relay/features/taste/domain/taste_models.dart';
import 'package:relay/features/taste/presentation/taste_routes.dart';
import 'package:relay/features/taste/presentation/widgets/equal_buttons.dart';
import 'package:relay/features/taste/presentation/widgets/taste_picture.dart';

import '../../../core/ui/goldens/golden_harness.dart';
import '../../../support/taste_app.dart';

const _network = RelayFailure(RelayErrorCode.network);

void main() {
  setUpAll(() async {
    // The letters of the test font are much wider than those of the app.
    await loadGoldenFonts();
    await initializeDateFormatting();
  });

  late FakeTasteRepository area;
  late TasteApp app;

  Future<void> open(
    WidgetTester tester, {
    TasteMember? member,
    void Function(FakeTasteRepository area)? prepare,
    bool settle = true,
  }) async {
    area = FakeTasteRepository(member ?? tasteMember());
    prepare?.call(area);
    app = TasteApp(area);
    await app.pump(tester, name: TasteRoutes.introductionName, settle: settle);
  }

  Future<void> nobody(
    WidgetTester tester,
    NoIntroduction reason, {
    TasteMember? member,
    int answered = 0,
  }) => open(
    tester,
    member: member,
    prepare: (area) => area
      ..introductionState = (introduction: null, reason: reason)
      ..answerCards(answered),
  );

  List<String> words(WidgetTester tester) => [
    for (final text in tester.widgetList<Text>(find.byType(Text))) ?text.data,
  ];

  testWidgets('loading, an error, then who it is', (tester) async {
    final gate = Completer<void>();
    await open(
      tester,
      settle: false,
      prepare: (area) => area
        ..gates['introduction'] = gate
        ..failures['introduction'] = _network,
    );
    await tester.pump();
    expect(find.text('Loading Memes'), findsOneWidget);
    gate.complete();
    await tester.pumpAndSettle();
    area.failures.clear();
    await tapText(tester, 'Retry');
    // The title of the page, and the block about the person.
    expect(find.text('Mango'), findsNWidgets(2));
    expect(find.byType(CardTile), findsNWidgets(3));
    expect(find.textContaining('Open until January 4, 2027'), findsOneWidget);
    expect(
      find.text(
        'If you both say yes, a chat opens. They only find out if you both say yes.',
      ),
      findsOneWidget,
    );
  });

  testWidgets('interested, then not now: nothing about the other person', (
    tester,
  ) async {
    await open(tester);
    await tapText(tester, 'Interested');
    expect(find.text('You said yes'), findsOneWidget);
    expect(find.text('If Mango says yes too, a chat opens.'), findsOneWidget);
    expect(app.opened, isEmpty);
    await tapText(tester, 'Not now');
    expect(find.textContaining('Saved: not now'), findsOneWidget);
    expect(area.called('reply'), ['reply i-1 interested', 'reply i-1 notNow']);
    // The page says the same whatever happened on the other side: it knows
    // only the own answer.
    final after = words(tester);
    await tester.pumpWidget(const SizedBox());
    await open(
      tester,
      prepare: (area) => area.introductionState = (
        introduction: tasteIntroduction(reply: IntroductionReply.notNow),
        reason: null,
      ),
    );
    expect(words(tester), after);
  });

  testWidgets('both said yes: once, with the way to the chat', (tester) async {
    await open(tester, prepare: (area) => area.chat = 'c-9');
    await tapText(tester, 'Interested');
    expect(find.text('You both said yes'), findsOneWidget);
    expect(find.text('Not now'), findsNothing);
    await tapText(tester, 'Open the chat');
    expect(app.opened, ['c-9']);
  });

  testWidgets('the person who said yes first finds the match', (tester) async {
    await open(
      tester,
      prepare: (area) => area.introductionState = (
        introduction: tasteIntroduction(
          reply: IntroductionReply.interested,
          conversationId: 'c-9',
        ),
        reason: null,
      ),
    );
    expect(find.text('You both said yes'), findsOneWidget);
    expect(find.text('Interested'), findsNothing);
    expect(find.text('Not now'), findsNothing);
    await tapText(tester, 'Open the chat');
    expect(app.opened, ['c-9']);
  });

  testWidgets('a double tap answers once', (tester) async {
    await open(tester);
    final gate = area.gates['reply'] = Completer<void>();
    final yes = find.widgetWithText(RelayButton, 'Interested');
    await tester.tap(yes);
    await tester.tap(yes);
    await tester.pump();
    await tester.tap(find.widgetWithText(RelayButton, 'Not now'));
    gate.complete();
    await tester.pumpAndSettle();
    expect(area.called('reply'), hasLength(1));
  });

  testWidgets('a failure says so and keeps the page', (tester) async {
    await open(tester, prepare: (area) => area.failures['reply'] = _network);
    await tapText(tester, 'Interested');
    expect(find.textContaining('Cannot reach the server'), findsOneWidget);
    expect(find.text('You said yes'), findsNothing);
    await tester.pump(const Duration(seconds: 5));
    await tester.pumpAndSettle();
    await tapText(tester, 'Not now');
    expect(find.textContaining('Cannot reach the server'), findsOneWidget);
    expect(find.textContaining('Saved'), findsNothing);
    expect(area.called('reply'), hasLength(2));
    expect(
      find.textContaining('If you both say yes, a chat opens.'),
      findsOneWidget,
    );
  });

  testWidgets('closed meanwhile: said, and read again', (tester) async {
    await open(
      tester,
      prepare: (area) =>
          area.failures['reply'] = const RelayFailure(RelayErrorCode.notFound),
    );
    area.introductionState = (
      introduction: null,
      reason: NoIntroduction.waiting,
    );
    await tapText(tester, 'Interested');
    expect(find.textContaining('changed in the meantime'), findsOneWidget);
    expect(find.text('Nobody right now'), findsOneWidget);
  });

  testWidgets('a report takes a reason, and says that it blocks', (
    tester,
  ) async {
    await open(tester);
    await tapText(tester, 'Report this person');
    // A tap only marks the reason; the way on is there once one is marked.
    final next = find.widgetWithText(RelayButton, 'Continue');
    expect(tester.widget<RelayButton>(next).onPressed, isNull);
    await tapText(tester, 'Spam or advertising');
    expect(find.byType(AlertDialog), findsNothing);
    expect(
      tester
          .widget<RelayChoiceRow>(
            find.widgetWithText(RelayChoiceRow, 'Spam or advertising'),
          )
          .selected,
      isTrue,
    );
    await tapText(tester, 'Continue');
    expect(find.textContaining('Reason: Spam or advertising'), findsOneWidget);
    expect(
      find.descendant(
        of: find.byType(AlertDialog),
        matching: find.textContaining('also blocks this person'),
      ),
      findsOneWidget,
    );
    await tapText(tester, 'Cancel');
    expect(area.called('report'), isEmpty);
    await tapText(tester, 'Report this person');
    await tapText(tester, 'Threats');
    await tapText(tester, 'Seems to be under 18');
    await tapText(tester, 'Continue');
    await tapText(tester, 'Report and block');
    expect(area.called('report'), ['report i-1 underage']);
    expect(find.text('Report sent'), findsOneWidget);
    expect(find.textContaining('This person is blocked'), findsOneWidget);
    expect(find.textContaining('Blocked people'), findsOneWidget);
    expect(find.text('Interested'), findsNothing);
    await tapText(tester, 'Back to Memes');
    expect(app.location, TasteRoutes.hub);
  });

  testWidgets('a report that fails after leaving the page is still told', (
    tester,
  ) async {
    await open(tester);
    final gate = area.gates['report'] = Completer<void>();
    area.failures['report'] = _network;
    await tapText(tester, 'Report this person');
    await tapText(tester, 'Threats');
    await tapText(tester, 'Continue');
    await tapText(tester, 'Report and block');
    app.router.goNamed(TasteRoutes.hubName);
    await tester.pumpAndSettle();
    gate.complete();
    await tester.pumpAndSettle();
    expect(find.textContaining('Cannot reach the server'), findsOneWidget);
  });

  testWidgets('the three reasons for nobody', (tester) async {
    await nobody(tester, NoIntroduction.notEnoughAnswers, answered: 5);
    expect(find.textContaining('Answer 15 more cards'), findsOneWidget);
    await tapText(tester, 'Swipe on cards');
    expect(app.location, '/memes/cards');

    for (final reason in [NoIntroduction.waiting, NoIntroduction.unknown]) {
      await tester.pumpWidget(const SizedBox());
      await nobody(tester, reason);
      expect(find.text('Nobody right now'), findsOneWidget);
    }

    await tester.pumpWidget(const SizedBox());
    await nobody(
      tester,
      NoIntroduction.switchedOff,
      member: tasteMember(introductions: false),
    );
    expect(find.text('Introductions are off'), findsOneWidget);
    await tapText(tester, 'Memes settings');
    expect(app.location, '/memes/settings');

    await tester.pumpWidget(const SizedBox());
    await nobody(
      tester,
      NoIntroduction.switchedOff,
      member: tasteMember(paused: true),
    );
    expect(find.text('You are paused'), findsOneWidget);
  });

  testWidgets('nobody yet, and nothing left to sort: to the own counts', (
    tester,
  ) async {
    area = FakeTasteRepository(tasteMember(), cards: 20)
      ..answerCards(20)
      ..introductionState = (
        introduction: null,
        reason: NoIntroduction.waiting,
      );
    app = TasteApp(area);
    await app.pump(tester, name: TasteRoutes.introductionName);
    expect(find.text('Nobody right now'), findsOneWidget);
    expect(find.text('Swipe on cards'), findsNothing);
    await tapText(tester, 'See your taste');
    expect(app.location, '/memes/yours');
  });

  testWidgets('answers the server does not know yet are not asked for', (
    tester,
  ) async {
    area = FakeTasteRepository(tasteMember(answered: 19), cards: 25)
      ..answerCards(20)
      ..introductionState = (
        introduction: null,
        reason: NoIntroduction.notEnoughAnswers,
      );
    app = TasteApp(area);
    await app.pump(tester, name: TasteRoutes.introductionName);
    expect(find.text('Nobody right now'), findsOneWidget);
  });

  testWidgets('a late match of the old account opens nothing', (tester) async {
    await open(tester, prepare: (area) => area.chat = 'c-old');
    final gate = area.gates['reply'] = Completer<void>();
    await tester.tap(find.widgetWithText(RelayButton, 'Interested'));
    await tester.pump();
    app.changeAccount(
      FakeTasteRepository(tasteMember(id: 'm-2'))
        ..introductionState = (
          introduction: null,
          reason: NoIntroduction.waiting,
        ),
    );
    gate.complete();
    await tester.pumpAndSettle();
    expect(find.text('You both said yes'), findsNothing);
    expect(find.text('Nobody right now'), findsOneWidget);
    expect(find.byType(SnackBar), findsNothing);
  });

  testWidgets('the own answer is marked for a screen reader', (tester) async {
    final semantics = tester.ensureSemantics();
    await open(tester);
    await tapText(tester, 'Interested');
    expect(
      tester.getSemantics(find.widgetWithText(RelayButton, 'Interested')),
      isSemantics(isSelected: true, isButton: true, label: 'Interested'),
    );
    semantics.dispose();
  });

  for (final (size, textScale, beside) in [
    (const Size(360, 640), 1.0, true),
    (const Size(360, 640), 2.0, false),
    (const Size(320, 568), 1.3, false),
  ]) {
    testWidgets('an answer moves and resizes neither button, '
        '${size.width.round()}, text $textScale', (tester) async {
      usePhone(tester, size);
      area = FakeTasteRepository(tasteMember());
      app = TasteApp(area);
      await app.pump(
        tester,
        name: TasteRoutes.introductionName,
        textScale: textScale,
      );
      Finder button(String label) => find.widgetWithText(RelayButton, label);
      List<Rect> places() => [
        for (final label in ['Not now', 'Interested'])
          tester.getRect(button(label)),
      ];
      List<RelayButtonVariant> looks() => [
        for (final label in ['Not now', 'Interested'])
          tester.widget<RelayButton>(button(label)).variant,
      ];
      final before = places();
      final [no, yes] = before;
      expect(no.size, yes.size);
      expect(no.height, greaterThanOrEqualTo(48));
      if (beside) {
        expect(no.right, lessThan(yes.left));
        expect(no.top, yes.top);
      } else {
        expect(yes.bottom, lessThan(no.top));
      }
      expect(looks(), everyElement(RelayButtonVariant.outlined));
      for (final (answer, expected) in [
        (
          'Interested',
          [RelayButtonVariant.outlined, RelayButtonVariant.primary],
        ),
        ('Not now', [RelayButtonVariant.primary, RelayButtonVariant.outlined]),
      ]) {
        await tapText(tester, answer);
        expect(places(), before, reason: 'after $answer');
        expect(looks(), expected);
        expect(
          find.descendant(
            of: button(answer),
            matching: find.byIcon(Icons.check_rounded),
          ),
          findsOneWidget,
        );
      }
      expect(tester.takeException(), isNull);
    });
  }

  testWidgets('right to left: "Not now" stays on the left', (tester) async {
    await tester.pumpWidget(
      MaterialApp(
        home: Directionality(
          textDirection: TextDirection.rtl,
          child: Scaffold(
            body: EqualButtons(
              no: (label: 'No', chosen: false, onPressed: () {}),
              yes: (label: 'Yes', chosen: true, onPressed: () {}),
            ),
          ),
        ),
      ),
    );
    expect(
      tester.getCenter(find.text('No')).dx,
      lessThan(tester.getCenter(find.text('Yes')).dx),
    );
  });
}
