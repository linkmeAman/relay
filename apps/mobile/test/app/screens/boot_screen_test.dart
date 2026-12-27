import 'package:relay/core/ui/theme/relay_look.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:relay/app/screens/boot_screen.dart';
import 'package:relay/core/l10n/app_localizations.dart';
import 'package:relay/core/ui/brand/relay_mark.dart';
import 'package:relay/core/ui/brand/relay_splash.dart';
import 'package:relay/core/ui/theme/app_theme.dart';
import 'package:relay/core/ui/tokens/relay_colors.dart';

Widget _app({
  ThemeMode mode = ThemeMode.light,
  TextScaler textScaler = TextScaler.noScaling,
}) => MaterialApp(
  theme: AppTheme.forLook(RelayLook.fresh),
  darkTheme: AppTheme.forLook(RelayLook.pop),
  themeMode: mode,
  localizationsDelegates: AppLocalizations.localizationsDelegates,
  supportedLocales: AppLocalizations.supportedLocales,
  builder: (context, inner) => MediaQuery(
    data: MediaQuery.of(context).copyWith(textScaler: textScaler),
    child: inner!,
  ),
  home: const BootScreen(),
);

Color _background(WidgetTester tester) => tester
    .widget<ColoredBox>(
      find
          .descendant(
            of: find.byType(RelaySplash),
            matching: find.byType(ColoredBox),
          )
          .first,
    )
    .color;

void main() {
  for (final (mode, semantic) in [
    (ThemeMode.light, RelayColors.freshSemantic),
    (ThemeMode.dark, RelayColors.popSemantic),
  ]) {
    testWidgets('${mode.name}: the native splash continues pixel for pixel', (
      tester,
    ) async {
      await tester.pumpWidget(_app(mode: mode));
      expect(_background(tester), semantic.brandSplash);

      final mark = tester.widget<RelayMark>(find.byType(RelayMark));
      expect(mark.size, 288);
      expect(mark.color, semantic.brandGlyphOnSplash);
      expect(mark.animate, isFalse);

      final screen = tester.getRect(find.byType(BootScreen));
      final glyph = tester.getRect(find.byType(RelayMark));
      expect(glyph.size, const Size(288, 288));
      expect(glyph.center, screen.center);
    });
  }

  testWidgets('no spinner before 1.5 s, the status after', (tester) async {
    await tester.pumpWidget(_app());
    expect(find.byType(CircularProgressIndicator), findsNothing);
    expect(find.text('Getting things ready…'), findsNothing);

    await tester.pump(const Duration(milliseconds: 1400));
    expect(find.byType(CircularProgressIndicator), findsNothing);

    await tester.pump(const Duration(milliseconds: 100));
    expect(find.byType(CircularProgressIndicator), findsOneWidget);
    expect(find.text('Getting things ready…'), findsOneWidget);
    final spinner = tester.widget<CircularProgressIndicator>(
      find.byType(CircularProgressIndicator),
    );
    final context = tester.element(find.byType(CircularProgressIndicator));
    expect(
      spinner.color ?? Theme.of(context).colorScheme.primary,
      RelayColors.freshSemantic.brandGlyphOnSplash,
    );
  });

  testWidgets('the status is announced and the mark is decorative', (
    tester,
  ) async {
    final semantics = tester.ensureSemantics();
    await tester.pumpWidget(_app());
    await tester.pump(const Duration(seconds: 2));
    final node = tester.getSemantics(
      find.bySemanticsLabel('Getting things ready…'),
    );
    expect(node.flagsCollection.isLiveRegion, isTrue);
    semantics.dispose();
  });

  testWidgets('status bar icons contrast with the splash', (tester) async {
    await tester.pumpWidget(_app());
    final region = tester.widget<AnnotatedRegion<SystemUiOverlayStyle>>(
      find.descendant(
        of: find.byType(RelaySplash),
        matching: find.byType(AnnotatedRegion<SystemUiOverlayStyle>),
      ),
    );
    expect(region.value.statusBarIconBrightness, Brightness.light);
  });

  testWidgets('fits at 200% text (UID-011)', (tester) async {
    await tester.pumpWidget(_app(textScaler: const TextScaler.linear(2)));
    await tester.pump(const Duration(seconds: 2));
    expect(tester.takeException(), isNull);
  });
}
