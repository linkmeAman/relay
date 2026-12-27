import 'package:relay/core/ui/theme/relay_look.dart';
import 'package:flutter/rendering.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:relay/core/l10n/app_localizations.dart';
import 'package:relay/core/l10n/app_localizations_en.dart';
import 'package:relay/core/ui/components/relay_chat_row.dart';
import 'package:relay/core/ui/components/relay_status_icon.dart';
import 'package:relay/core/ui/theme/app_theme.dart';

import '../goldens/golden_harness.dart';
import '../tokens/contrast_test.dart' show contrastOf;
import 'harness.dart';

const _arabic = '\u0623\u0631\u0627\u0643 \u063a\u062f\u0627';
const _arabicWord = '\u0645\u0633\u0648\u062f\u0629:';

/// The app in a language whose word for a draft is Arabic.
class _ArabicWord extends LocalizationsDelegate<AppLocalizations> {
  const _ArabicWord();

  @override
  bool isSupported(Locale locale) => true;

  @override
  Future<AppLocalizations> load(Locale locale) async => _ArabicTexts();

  @override
  bool shouldReload(_ArabicWord old) => false;
}

class _ArabicTexts extends AppLocalizationsEn {
  @override
  String get uiDraft => _arabicWord;
}

/// A chat with unsent text (ADR-061), with the app's own fonts, so that widths
/// are those of a phone (UID-011, UID-013).
void main() {
  setUpAll(loadGoldenFonts);

  Future<void> pumpRow(
    WidgetTester tester, {
    String text = 'See you at noon',
    String title = '@asha',
    String time = '09:41',
    Size size = const Size(360, 640),
    TextScaler scale = TextScaler.noScaling,
    Brightness brightness = Brightness.light,
    bool arabicWord = false,
  }) async {
    usePhone(tester, size: size);
    await tester.pumpWidget(
      MaterialApp(
        theme: AppTheme.forLook(RelayLook.fresh),
        darkTheme: AppTheme.forLook(RelayLook.pop),
        themeMode: brightness == Brightness.dark
            ? ThemeMode.dark
            : ThemeMode.light,
        localizationsDelegates: [
          if (arabicWord) const _ArabicWord(),
          ...AppLocalizations.localizationsDelegates,
        ],
        supportedLocales: AppLocalizations.supportedLocales,
        builder: (context, inner) => MediaQuery(
          data: MediaQuery.of(context).copyWith(textScaler: scale),
          child: inner!,
        ),
        home: Scaffold(
          body: RelayChatRow(
            handle: 'asha',
            title: title,
            preview: text,
            previewKind: RelayPreviewKind.draft,
            // A tick beside a draft would speak of another text.
            previewStatus: RelayMessageStatus.pending,
            time: time,
            semanticsLabel: '$title, $time, Draft: $text',
            onTap: () {},
          ),
        ),
      ),
    );
    await tester.pumpAndSettle();
  }

  RenderParagraph paragraph(WidgetTester tester, String text) =>
      tester.renderObject(find.text(text));

  for (final brightness in Brightness.values) {
    testWidgets(
      'the word stands out by weight and colour, ${brightness.name}',
      (tester) async {
        await pumpRow(tester, brightness: brightness);
        final scheme = schemeOf(tester, find.byType(RelayChatRow));
        expect(scheme.brightness, brightness);
        final word = tester.widget<Text>(find.text('Draft:')).style!;
        expect(
          (word.color, word.fontWeight),
          (scheme.secondary, FontWeight.w600),
        );
        expect(contrastOf(word.color!, scheme.surface), greaterThan(4.5));
        final text = tester.widget<Text>(find.text('See you at noon')).style!;
        expect(text.color, scheme.onSurfaceVariant);
        expect(text.fontWeight, isNot(FontWeight.w600));
        expect(contrastOf(text.color!, scheme.surface), greaterThan(4.5));
        expect(find.byType(RelayStatusIcon), findsNothing);
      },
    );

    testWidgets('at 200% only the text is cut, ${brightness.name}', (
      tester,
    ) async {
      final long = 'See you at noon ' * 5;
      await pumpRow(
        tester,
        text: long,
        title: '@a_very_long_handle_for_testing',
        time: 'Dec 25, 2025',
        scale: doubleText,
        brightness: brightness,
      );
      expect(tester.takeException(), isNull);
      expect(paragraph(tester, 'Draft:').didExceedMaxLines, isFalse);
      expect(paragraph(tester, long).didExceedMaxLines, isTrue);
      final word = tester.getRect(find.text('Draft:'));
      final text = tester.getRect(find.text(long));
      expect(text.left, word.right + 4);
      expect(
        text.right,
        lessThanOrEqualTo(tester.getRect(find.text('Dec 25, 2025')).left - 8),
      );
    });
  }

  testWidgets('a row too narrow for the word does not overflow', (
    tester,
  ) async {
    await pumpRow(
      tester,
      time: 'Dec 25, 2025',
      size: const Size(300, 640),
      scale: doubleText,
    );
    expect(tester.takeException(), isNull);
  });

  testWidgets('word and text each have their own direction', (tester) async {
    TextDirection of(String text) => paragraph(tester, text).textDirection;
    const ltr = TextDirection.ltr;
    const rtl = TextDirection.rtl;

    for (final (text, direction) in [
      ('See you at noon', ltr),
      (_arabic, rtl),
      // The first letter decides, not what stands before it.
      ('\u{1F44B} 12 $_arabic', rtl),
      ('\u{1F44B} hello $_arabic', ltr),
      ('12:30', ltr),
    ]) {
      await pumpRow(tester, text: text);
      expect(of(text), direction, reason: text);
      expect(of('Draft:'), ltr, reason: text);
      final word = tester.getRect(find.text('Draft:'));
      expect(tester.getRect(find.text(text)).left, word.right + 4);
    }

    await pumpRow(tester, arabicWord: true);
    expect(of(_arabicWord), rtl);
    expect(of('See you at noon'), ltr);
  });
}
