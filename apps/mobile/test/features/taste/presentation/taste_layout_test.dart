import 'package:flutter/rendering.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:intl/date_symbol_data_local.dart';
import 'package:material_ui/material_ui.dart';
import 'package:relay/features/taste/domain/taste_models.dart';
import 'package:relay/features/taste/presentation/taste_routes.dart';
import 'package:relay/features/taste/presentation/widgets/answer_buttons.dart';
import 'package:relay/features/taste/presentation/widgets/deck_notes.dart';
import 'package:relay/features/taste/presentation/widgets/taste_chip.dart';
import 'package:relay/features/taste/presentation/widgets/taste_picture.dart';

import '../../../core/ui/goldens/golden_harness.dart';
import '../../../support/taste_app.dart';

const _small = Size(320, 568);
const _low = Size(568, 320);

/// Every phone and text size with both themes; an overflow fails the test by
/// itself (UID-003, UID-011).
void _everywhere(
  String what,
  Future<void> Function(
    WidgetTester tester,
    Size size,
    double textScale,
    Brightness brightness,
  )
  body,
) {
  for (final size in [
    _small,
    _low,
    const Size(360, 640),
    const Size(900, 1000),
  ]) {
    for (final textScale in [1.0, 1.3, 2.0]) {
      final brightness = textScale == 1.3 ? Brightness.dark : Brightness.light;
      testWidgets('$what, ${size.width.round()}x${size.height.round()}, '
          'text $textScale, ${brightness.name}', (tester) async {
        usePhone(tester, size);
        await body(tester, size, textScale, brightness);
      });
    }
  }
}

void main() {
  setUpAll(() async {
    await loadGoldenFonts();
    await initializeDateFormatting();
  });

  _everywhere('every state of every page', (
    tester,
    size,
    textScale,
    brightness,
  ) async {
    Future<TasteApp> show(TasteAccess access, String name) async {
      await tester.pumpWidget(const SizedBox());
      final app = TasteApp(
        FakeTasteRepository(access)..answerCards(2, likes: 1),
      );
      await app.pump(
        tester,
        name: name,
        textScale: textScale,
        brightness: brightness,
      );
      expect(tester.takeException(), isNull, reason: '$name $access');
      expect(
        Theme.of(tester.element(find.byType(Scaffold).last)).brightness,
        brightness,
      );
      return app;
    }

    for (final access in <TasteAccess>[
      const TasteUnavailable(leaveId: 'm-1', introductionId: 'i-1'),
      const TasteRefused(),
      const TasteNewcomer(),
    ]) {
      await show(access, TasteRoutes.hubName);
    }
    final member = tasteMember(paused: true);
    for (final name in [
      TasteRoutes.hubName,
      TasteRoutes.yoursName,
      TasteRoutes.introductionName,
      TasteRoutes.settingsName,
      TasteRoutes.profileName,
    ]) {
      await show(member, name);
    }
    // After an answer the introduction has other words and a chosen button.
    await show(member, TasteRoutes.introductionName);
    await tapText(tester, 'Interested');
    await tapText(tester, 'Report this person');
    expect(tester.takeException(), isNull);
    await tapText(tester, 'Threats');
    await tapText(tester, 'Continue');
    expect(tester.takeException(), isNull);
    await tapText(tester, 'Report and block');
    expect(find.text('Report sent'), findsOneWidget);
    expect(tester.takeException(), isNull);
    await tapText(tester, 'Back to Memes');
  });

  _everywhere('the words after a like are whole, also a chosen one', (
    tester,
    size,
    textScale,
    brightness,
  ) async {
    await TasteApp(FakeTasteRepository(tasteMember())).pump(
      tester,
      name: TasteRoutes.deckName,
      textScale: textScale,
      brightness: brightness,
    );
    await tapText(tester, 'I like it');
    for (final word in [
      'So me',
      'Dark but funny',
      'Sending this to a friend',
    ]) {
      final chip = find.widgetWithText(TasteChip, word, skipOffstage: false);
      for (var tap = 0; tap < 2; tap++) {
        final text = tester.renderObject<RenderParagraph>(
          find.descendant(of: chip, matching: find.byType(RichText)).last,
        );
        expect(
          text.getMaxIntrinsicHeight(text.size.width),
          lessThanOrEqualTo(text.size.height),
          reason: '$word, tapped $tap times',
        );
        if (tap == 0) await tapText(tester, word);
      }
    }
    expect(tester.takeException(), isNull);
  });

  _everywhere('a match and the end of the deck', (
    tester,
    size,
    textScale,
    brightness,
  ) async {
    for (final name in [
      TasteRoutes.hubName,
      TasteRoutes.introductionName,
      TasteRoutes.deckName,
    ]) {
      await tester.pumpWidget(const SizedBox());
      final area =
          FakeTasteRepository(
              tasteMember(),
              cards: name == TasteRoutes.hubName ? 21 : 1,
            )
            ..answerCards(name == TasteRoutes.hubName ? 20 : 0)
            ..kept[name == TasteRoutes.hubName
                ? 'card-21'
                : 'card-1'] = TasteCardAnswer(
              cardId: name == TasteRoutes.hubName ? 'card-21' : 'card-1',
              answer: TasteAnswer.skip,
            )
            ..introductionState = (
              introduction: tasteIntroduction(conversationId: 'c-9'),
              reason: null,
            );
      await TasteApp(
        area,
      ).pump(tester, name: name, textScale: textScale, brightness: brightness);
      expect(tester.takeException(), isNull, reason: name);
      await tapText(
        tester,
        name == TasteRoutes.deckName
            ? 'Show skipped memes again'
            : 'Open the chat',
      );
      expect(tester.takeException(), isNull, reason: name);
    }
  });

  _everywhere('looking for somebody, found and answered', (
    tester,
    size,
    textScale,
    brightness,
  ) async {
    for (final introduction in [
      null,
      tasteIntroduction(),
      tasteIntroduction(reply: IntroductionReply.interested),
      tasteIntroduction(reply: IntroductionReply.notNow),
    ]) {
      for (final name in [TasteRoutes.hubName, TasteRoutes.introductionName]) {
        await tester.pumpWidget(const SizedBox());
        final area = FakeTasteRepository(tasteMember(), cards: 40)
          ..answerCards(23)
          ..introductionState = (
            introduction: introduction,
            reason: introduction == null ? NoIntroduction.waiting : null,
          );
        final app = TasteApp(area);
        await app.pump(
          tester,
          name: name,
          textScale: textScale,
          brightness: brightness,
        );
        expect(tester.takeException(), isNull, reason: name);
        if (name == TasteRoutes.hubName) {
          await tapText(tester, 'Sort more memes');
          expect(app.location, '/memes/cards');
        } else if (introduction != null) {
          await tapText(tester, 'Interested');
          expect(find.text('You said yes'), findsOneWidget);
        }
        expect(tester.takeException(), isNull, reason: name);
      }
    }
  });

  _everywhere('joining', (tester, size, textScale, brightness) async {
    final area = FakeTasteRepository(const TasteNewcomer());
    await TasteApp(area).pump(
      tester,
      name: TasteRoutes.joinName,
      textScale: textScale,
      brightness: brightness,
    );
    await tapText(tester, 'Continue');
    final consent = find.byType(Checkbox);
    await tester.ensureVisible(consent);
    await tester.pumpAndSettle();
    await tester.tap(consent);
    await tester.pumpAndSettle();
    await tapText(tester, 'Continue');
    await typeInto(tester, 'birth-date', '24 03 1990');
    await tapText(tester, 'Continue');
    await typeInto(tester, 'nickname', 'Kiwi');
    await typeInto(tester, 'city', 'Pune');
    await tapText(tester, 'Join');
    expect(area.joined!.adult, isTrue);
  });

  _everywhere('the deck keeps a card and both answers', (
    tester,
    size,
    textScale,
    brightness,
  ) async {
    final area = FakeTasteRepository(tasteMember());
    await TasteApp(area).pump(
      tester,
      name: TasteRoutes.deckName,
      textScale: textScale,
      brightness: brightness,
    );
    final top = find.byKey(const ValueKey('top-card'));
    expect(tester.getSize(top).height, greaterThan(100));
    for (final answer in ['I like it', 'Not for me']) {
      final button = find.widgetWithText(AnswerButton, answer);
      expect(tester.getSize(button).height, greaterThanOrEqualTo(48));
      await tapText(tester, answer);
    }
    expect(area.kept, hasLength(2));
    // What does not fit is within reach by scrolling beside or on the card.
    if (size == _low) {
      final button = find.widgetWithText(AnswerButton, 'Not for me');
      await tester.drag(top, const Offset(0, 400));
      await tester.pumpAndSettle();
      final before = tester.getRect(button).top;
      await tester.drag(top, const Offset(0, -100));
      await tester.pumpAndSettle();
      expect(tester.getRect(button).top, lessThan(before));
      expect(area.kept, hasLength(2), reason: 'scrolling is no answer');
    }
    expect(tester.takeException(), isNull);
  });

  _everywhere('the notice after enough answers fits with the card', (
    tester,
    size,
    textScale,
    brightness,
  ) async {
    for (final introductions in [true, false]) {
      await tester.pumpWidget(const SizedBox());
      final area =
          FakeTasteRepository(
              tasteMember(introductions: introductions),
              cards: 22,
            )
            ..answerCards(19)
            ..introductionState = (
              introduction: null,
              reason: NoIntroduction.waiting,
            );
      await TasteApp(area).pump(
        tester,
        name: TasteRoutes.deckName,
        textScale: textScale,
        brightness: brightness,
      );
      await tapText(tester, 'I like it');
      // An overflow would be an exception.
      expect(tester.takeException(), isNull);
      await tester.pump(DeckAfterTwenty.wait);
      if (introductions) {
        expect(find.text('Done. Now we look for somebody'), findsOneWidget);
        expect(find.text('What happens next'), findsOneWidget);
        await tapText(tester, 'Back to Memes');
      } else {
        expect(find.text('Done sorting'), findsOneWidget);
        await tapText(tester, 'Open Memes settings');
      }
      expect(tester.takeException(), isNull);

      await tester.pumpWidget(const SizedBox());
      final second =
          FakeTasteRepository(
              tasteMember(introductions: introductions),
              cards: 22,
            )
            ..answerCards(19)
            ..introductionState = (
              introduction: null,
              reason: NoIntroduction.waiting,
            );
      await TasteApp(second).pump(
        tester,
        name: TasteRoutes.deckName,
        textScale: textScale,
        brightness: brightness,
      );
      await tapText(tester, 'I like it');
      await tester.pump(DeckAfterTwenty.wait);
      await tapText(tester, 'Sort more memes');
      expect(find.text('So me', skipOffstage: false), findsOneWidget);
      final top = find.byKey(const ValueKey('top-card'));
      // On small/low phones at 200% text the card gives way so both answers stay visible.
      expect(
        tester.getSize(top).height,
        greaterThan(
          size == _low || (textScale == 2.0 && size.height <= 640) ? 100 : 150,
        ),
      );
      await tapText(tester, 'Not for me');
      expect(second.kept, hasLength(21));
      expect(tester.takeException(), isNull);
    }
  });

  testWidgets('like and not for me have the same size', (tester) async {
    for (final size in [const Size(360, 640), _small]) {
      for (final textScale in [1.0, 1.3, 2.0]) {
        await tester.pumpWidget(const SizedBox());
        usePhone(tester, size);
        await TasteApp(FakeTasteRepository(tasteMember()))
            .pump(tester, name: TasteRoutes.deckName, textScale: textScale);
        final [yesFinder, noFinder] = [
          for (final answer in ['I like it', 'Not for me'])
            find.widgetWithText(AnswerButton, answer),
        ];
        final yes = tester.getRect(yesFinder);
        final no = tester.getRect(noFinder);
        expect(yes.size, no.size, reason: '$size textScale=$textScale');
        expect(yes.height, greaterThanOrEqualTo(56));
        if (size.width >= 360) {
          expect(no.right, lessThanOrEqualTo(yes.left));
          expect(yes.top, no.top);
          expect(yes.bottom, lessThanOrEqualTo(size.height));
          expect(no.bottom, lessThanOrEqualTo(size.height));
          if (textScale == 2.0) {
            final icon = tester.getRect(
              find.descendant(of: yesFinder, matching: find.byType(Icon)),
            );
            final label = tester.getRect(
              find.descendant(of: yesFinder, matching: find.text('I like it')),
            );
            expect(icon.bottom, lessThanOrEqualTo(label.top));
          }
        }
      }
    }

    // When words do not fit beside each other they stack, still both visible
    // together while the picture card gives way.
    await tester.pumpWidget(const SizedBox());
    usePhone(tester, const Size(300, 640));
    await TasteApp(FakeTasteRepository(tasteMember()))
        .pump(tester, name: TasteRoutes.deckName, textScale: 2.0);
    final yes = tester.getRect(find.widgetWithText(AnswerButton, 'I like it'));
    final no = tester.getRect(find.widgetWithText(AnswerButton, 'Not for me'));
    expect(yes.size, no.size);
    expect(yes.bottom, lessThanOrEqualTo(no.top));
    expect(no.bottom, lessThanOrEqualTo(640));
    expect(
      tester.getSize(find.byKey(const ValueKey('top-card'))).height,
      greaterThan(100),
    );
  });

  testWidgets('a picture shows whole', (tester) async {
    await TasteApp(FakeTasteRepository(tasteMember()))
        .pump(tester, name: TasteRoutes.deckName);
    final image = tester.widget<Image>(
      find
          .descendant(of: find.byType(CardFace), matching: find.byType(Image))
          .last,
    );
    expect(image.fit, BoxFit.contain);
  });

  testWidgets('every page has labelled targets of 48 dp', (tester) async {
    final semantics = tester.ensureSemantics();
    for (final (access, name) in <(TasteAccess, String)>[
      (const TasteNewcomer(), TasteRoutes.hubName),
      (const TasteNewcomer(), TasteRoutes.joinName),
      (tasteMember(), TasteRoutes.hubName),
      (tasteMember(), TasteRoutes.deckName),
      (tasteMember(), TasteRoutes.yoursName),
      (tasteMember(), TasteRoutes.introductionName),
      (tasteMember(), TasteRoutes.settingsName),
      (tasteMember(), TasteRoutes.profileName),
    ]) {
      await tester.pumpWidget(const SizedBox());
      await TasteApp(FakeTasteRepository(access)..answerCards(2, likes: 2))
          .pump(tester, name: name);
      await expectLater(tester, meetsGuideline(androidTapTargetGuideline));
      await expectLater(tester, meetsGuideline(labeledTapTargetGuideline));
    }
    await tester.pumpWidget(const SizedBox());
    final after20 = FakeTasteRepository(tasteMember(), cards: 22)
      ..answerCards(19)
      ..introductionState = (
        introduction: null,
        reason: NoIntroduction.waiting,
      );
    await TasteApp(after20).pump(tester, name: TasteRoutes.deckName);
    await tapText(tester, 'I like it');
    await expectLater(tester, meetsGuideline(androidTapTargetGuideline));
    await expectLater(tester, meetsGuideline(labeledTapTargetGuideline));
    semantics.dispose();
  });
}
