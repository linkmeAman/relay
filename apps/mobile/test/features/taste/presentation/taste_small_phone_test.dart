import 'package:flutter_test/flutter_test.dart';
import 'package:intl/date_symbol_data_local.dart';
import 'package:material_ui/material_ui.dart';
import 'package:relay/core/ui/components/relay_button.dart';
import 'package:relay/features/taste/domain/taste_models.dart';
import 'package:relay/features/taste/presentation/taste_routes.dart';
import 'package:relay/features/taste/presentation/widgets/deck_notes.dart';
import 'package:relay/features/taste/presentation/widgets/taste_journey.dart';
import 'package:relay/features/taste/presentation/widgets/taste_picture.dart';

import '../../../core/ui/goldens/golden_harness.dart';
import '../../../support/taste_app.dart';

/// What the app takes of the page around it: the status bar above, and the
/// bar with the three areas at the bottom.
const _statusBar = 24.0;
const _areas = 92.0;

/// What a person sees on a small phone without scrolling. The bundled fonts
/// are loaded, since the letters of the test font are much wider.
void main() {
  setUpAll(() async {
    await loadGoldenFonts();
    await initializeDateFormatting();
  });

  Future<TasteApp> show(
    WidgetTester tester,
    Size size, {
    required String name,
    required double textScale,
    TasteMember? member,
    int answered = 0,
    int cards = 40,
    TasteIntroduction? introduction,
  }) async {
    await tester.pumpWidget(const SizedBox());
    usePhone(tester, size);
    final app = TasteApp(
      FakeTasteRepository(member ?? tasteMember(), cards: cards)
        ..answerCards(answered)
        ..introductionState = (
          introduction: introduction,
          reason: introduction == null ? NoIntroduction.waiting : null,
        ),
    );
    await app.pump(tester, name: name, textScale: textScale);
    return app;
  }

  testWidgets('first page: the main button, then the steps', (tester) async {
    for (final (answered, member, introduction, button) in [
      (12, tasteMember(), null, 'Sort memes'),
      (23, tasteMember(), tasteIntroduction(), 'Meet Mango'),
      (23, tasteMember(paused: true), null, 'Open Memes settings'),
    ]) {
      await show(
        tester,
        const Size(320, 568),
        name: TasteRoutes.hubName,
        textScale: 1.3,
        member: member,
        answered: answered,
        introduction: introduction,
      );
      final rect = tester.getRect(find.widgetWithText(RelayButton, button));
      expect(rect.bottom, lessThan(568 - _statusBar - _areas), reason: button);
      final steps = find.byType(TasteJourney);
      if (member.membership.paused) {
        expect(steps, findsNothing);
      } else {
        expect(tester.getRect(steps).top, greaterThan(rect.bottom));
      }
    }
  });

  testWidgets('first page, waiting: the way to more memes comes clear of the '
      'bar', (tester) async {
    for (final (size, textScale) in [
      (const Size(320, 568), 1.3),
      (const Size(360, 640), 1.0),
      (const Size(360, 640), 2.0),
    ]) {
      final app = await show(
        tester,
        Size(size.width, size.height - _statusBar - _areas),
        name: TasteRoutes.hubName,
        textScale: textScale,
        answered: 23,
      );
      expect(find.text('We are looking for somebody'), findsOneWidget);
      final button = find.widgetWithText(RelayButton, 'Sort more memes');
      await tester.scrollUntilVisible(button, 100);
      await tester.ensureVisible(button);
      await tester.pumpAndSettle();
      final page = tester.getRect(find.byType(ListView));
      final rect = tester.getRect(button);
      expect(rect.top, greaterThanOrEqualTo(page.top));
      expect(rect.bottom, lessThanOrEqualTo(page.bottom));
      await tester.tap(button.hitTestable());
      await tester.pumpAndSettle();
      expect(app.location, '/memes/cards');
      expect(tester.takeException(), isNull);
    }
  });

  testWidgets('first page, somebody found: all of the block is in sight', (
    tester,
  ) async {
    await show(
      tester,
      const Size(360, 640 - _statusBar),
      name: TasteRoutes.hubName,
      textScale: 1,
      answered: 23,
      introduction: tasteIntroduction(),
    );
    expect(find.byType(CardTile), findsNWidgets(3));
    expect(
      tester.getRect(find.widgetWithText(RelayButton, 'Meet Mango')).bottom,
      lessThan(640 - _statusBar - _areas),
    );
  });

  testWidgets('first page: every state with large text and a long nickname', (
    tester,
  ) async {
    for (final introduction in [
      null,
      for (final reply in [null, ...IntroductionReply.values])
        TasteIntroduction(
          id: 'i-1',
          nickname: 'Somebody With A Longer Name 30',
          shared: tasteCards(3),
          closesAt: DateTime(2027, 1, 4, 18),
          reply: reply,
        ),
    ]) {
      for (final size in [const Size(320, 568), const Size(360, 640)]) {
        await show(
          tester,
          size,
          name: TasteRoutes.hubName,
          textScale: 2,
          answered: 23,
          introduction: introduction,
        );
        await tester.scrollUntilVisible(find.text('Sort more memes'), 100);
        expect(tester.takeException(), isNull);
        await show(
          tester,
          size,
          name: TasteRoutes.introductionName,
          textScale: 2,
          answered: 23,
          introduction: introduction,
        );
        expect(tester.takeException(), isNull);
      }
    }
  });

  testWidgets('introduction: what an answer leads to needs no scrolling', (
    tester,
  ) async {
    // Also with the bar of three buttons that some phones have at the bottom.
    const threeButtons = 48.0;
    for (final (reply, says) in [
      (null, 'If you both say yes, a chat opens.'),
      (IntroductionReply.interested, 'If Mango says yes too'),
      (IntroductionReply.notNow, 'Saved: not now.'),
    ]) {
      await show(
        tester,
        const Size(360, 640 - _statusBar - threeButtons),
        name: TasteRoutes.introductionName,
        textScale: 1,
        introduction: tasteIntroduction(reply: reply),
      );
      final words = tester.getRect(find.textContaining(says));
      final memes = tester.getRect(find.byType(CardTile).first);
      final answers = tester.getRect(
        find.widgetWithText(RelayButton, 'Interested'),
      );
      expect(words.top, greaterThan(memes.bottom));
      expect(words.bottom, lessThan(answers.top), reason: says);
      expect(
        find.text('You can change your answer until it closes.').hitTestable(),
        findsOneWidget,
      );
    }
  });

  testWidgets('introduction: the shared memes show above the answers', (
    tester,
  ) async {
    await show(
      tester,
      const Size(320, 568),
      name: TasteRoutes.introductionName,
      textScale: 1.3,
      introduction: tasteIntroduction(),
    );
    final answers = find.widgetWithText(RelayButton, 'Interested');
    expect(
      tester.getRect(find.byType(CardTile).first).bottom + _statusBar,
      lessThan(tester.getRect(answers).top),
    );
  });

  testWidgets('cards: undo needs no scrolling', (tester) async {
    final app = await show(
      tester,
      const Size(320, 568 - _statusBar),
      name: TasteRoutes.deckName,
      textScale: 1.3,
    );
    await tapText(tester, 'I like it');
    expect(find.text('Undo'), findsNothing, reason: 'one is enough');
    expect(find.text('Skip'), findsNothing, reason: 'moved to the app bar');
    await tester.tap(find.byTooltip('Undo').hitTestable());
    await tester.pumpAndSettle();
    expect(app.repository.kept['card-1']!.answer, TasteAnswer.none);
    await tester.tap(find.byTooltip('Skip').hitTestable());
    await tester.pumpAndSettle();
    expect(app.repository.kept['card-1']!.answer, TasteAnswer.skip);

    // With room for it, both have their words.
    await show(
      tester,
      const Size(392, 800),
      name: TasteRoutes.deckName,
      textScale: 1,
    );
    expect(find.text('Sort memes'), findsOneWidget);
    expect(find.text('1 of 40'), findsOneWidget);
    expect(find.text('Undo').hitTestable(), findsOneWidget);
    expect(find.text('Skip').hitTestable(), findsOneWidget);
    expect(find.byTooltip('Undo'), findsNothing);
    expect(find.byTooltip('Skip'), findsNothing);
  });

  testWidgets('after 20 answers on 360x640, both buttons show without '
      'scrolling and second is 48 dp high', (tester) async {
    await show(
      tester,
      const Size(360, 640 - _statusBar),
      name: TasteRoutes.deckName,
      textScale: 1,
      answered: 19,
    );
    await tapText(tester, 'I like it');
    final back = tester.getRect(
      find.widgetWithText(RelayButton, 'Back to Memes'),
    );
    final more = tester.getRect(
      find.widgetWithText(RelayButton, 'Sort more memes'),
    );
    expect(more.height, 48);
    final scrollable = tester.getRect(
      find
          .descendant(
            of: find.byType(DeckAfterTwenty),
            matching: find.byType(SingleChildScrollView),
          )
          .first,
    );
    expect(back.top, greaterThanOrEqualTo(scrollable.top));
    expect(more.bottom, lessThanOrEqualTo(scrollable.bottom));
    await tester.pump(DeckAfterTwenty.wait);
    expect(
      find.widgetWithText(RelayButton, 'Back to Memes').hitTestable(),
      findsOneWidget,
    );
    expect(
      find.widgetWithText(RelayButton, 'Sort more memes').hitTestable(),
      findsOneWidget,
    );
  });

  testWidgets('after the last card every word shows at once', (tester) async {
    for (final skipped in [false, true]) {
      final app = await show(
        tester,
        const Size(320, 640),
        name: TasteRoutes.deckName,
        textScale: 2,
        answered: skipped ? 38 : 39,
      );
      if (skipped) {
        await tester.tap(find.byTooltip('Skip'));
        await tester.pumpAndSettle();
      }
      await tapText(tester, 'I like it');
      expect(app.location, '/memes/cards');
      final words = find.descendant(
        of: find.byType(DeckEnd),
        matching: find.byType(Text),
      );
      expect(words, findsNWidgets(2));
      expect(
        find.descendant(
          of: find.byType(DeckEnd),
          matching: find.byType(Scrollable),
        ),
        findsNothing,
      );
      final end = tester.getRect(find.byType(DeckEnd));
      final all = tester
          .getRect(words.first)
          .expandToInclude(tester.getRect(words.last));
      expect(end.top, lessThanOrEqualTo(all.top));
      expect(end.bottom, greaterThanOrEqualTo(all.bottom));
      final page = tester.getRect(
        find
            .ancestor(
              of: find.byType(DeckEnd),
              matching: find.byType(SingleChildScrollView),
            )
            .first,
      );
      expect(all.height, lessThan(page.height), reason: 'fits on one page');
      expect(tester.takeException(), isNull);
    }
  });

  testWidgets('introduction: the way to report is in sight', (tester) async {
    await show(
      tester,
      const Size(360, 640 - _statusBar),
      name: TasteRoutes.introductionName,
      textScale: 1,
      introduction: tasteIntroduction(),
    );
    await tester.tap(find.byTooltip('Report this person').hitTestable());
    await tester.pumpAndSettle();
    expect(find.text('Why do you report this person?'), findsOneWidget);
    await tapText(tester, 'Threats');
    await tapText(tester, 'Continue');
    await tapText(tester, 'Report and block');
    // Somebody in danger reads this first.
    final danger = find.textContaining('In danger?').hitTestable();
    expect(danger, findsOneWidget);
    expect(
      tester.getRect(danger).top,
      lessThan(tester.getRect(find.text('We look at your report.')).top),
    );
  });
}
