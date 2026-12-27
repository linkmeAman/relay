import 'package:relay/core/ui/theme/relay_look.dart';

import 'dart:convert';

import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:relay/core/l10n/app_localizations.dart';
import 'package:relay/core/ui/theme/app_theme.dart';

/// How many times [loadGoldenFonts] actually loaded the fonts.
int goldenFontLoads = 0;

/// The families [loadGoldenFonts] registered, with their asset files.
final Map<String, List<String>> goldenFontFamilies = {};

/// Loads the bundled fonts (`assets/fonts/*.ttf`: Sora and Inter, plus the
/// Material icon font) with [FontLoader], so goldens show the real type
/// instead of Ahem boxes (`design/11` §9). Call it from `setUpAll`; it loads
/// once per test isolate and asserts the bundled families are all there.
Future<void> loadGoldenFonts() async {
  if (goldenFontLoads > 0) return;
  final manifest = jsonDecode(
    await rootBundle.loadString('FontManifest.json'),
  ) as List<dynamic>;
  for (final entry in manifest.cast<Map<String, dynamic>>()) {
    final family = entry['family'] as String;
    final assets = [
      for (final font in (entry['fonts'] as List<dynamic>))
        (font as Map<String, dynamic>)['asset'] as String,
    ];
    final loader = FontLoader(family);
    for (final asset in assets) {
      loader.addFont(rootBundle.load(asset));
    }
    await loader.load();
    goldenFontFamilies[family] = assets;
  }
  goldenFontLoads += 1;
  final bundled = goldenFontFamilies.values
      .expand((assets) => assets)
      .where((asset) => asset.startsWith('assets/fonts/'))
      .toSet();
  expect(bundled, {
    'assets/fonts/Sora-SemiBold.ttf',
    'assets/fonts/Sora-Bold.ttf',
    'assets/fonts/Inter-Regular.ttf',
    'assets/fonts/Inter-Medium.ttf',
    'assets/fonts/Inter-SemiBold.ttf',
  }, reason: 'goldens must render the bundled Sora and Inter');
}

/// One golden scene: what to build, whether it holds text (and so gets a
/// `text200` golden), and an optional step that opens an overlay.
class GoldenCase {
  const GoldenCase(this.build, {this.hasText = true, this.open});

  final Widget Function() build;
  final bool hasText;
  final Future<void> Function(WidgetTester tester)? open;
}

/// The golden variants of `design/11` §9.
enum GoldenVariant { light, dark, sunset, text200 }

/// Pumps [scene] in a pinned theme and compares it with
/// `components/<variant>_<name>.png`.
Future<void> expectComponentGolden(
  WidgetTester tester,
  String name,
  GoldenCase scene,
  GoldenVariant variant,
) async {
  tester.view.physicalSize = const Size(800, 600);
  tester.view.devicePixelRatio = 1;
  addTearDown(tester.view.reset);
  await tester.pumpWidget(
    MaterialApp(
      debugShowCheckedModeBanner: false,
      // Pinned so the golden never depends on the machine's appearance.
      theme: AppTheme.forLook(switch (variant) {
        GoldenVariant.dark => RelayLook.pop,
        GoldenVariant.sunset => RelayLook.sunset,
        _ => RelayLook.fresh,
      }),
      localizationsDelegates: AppLocalizations.localizationsDelegates,
      supportedLocales: AppLocalizations.supportedLocales,
      builder: (context, child) => MediaQuery(
        data: MediaQuery.of(context).copyWith(
          textScaler: variant == GoldenVariant.text200
              ? const TextScaler.linear(2)
              : TextScaler.noScaling,
          // Pulses, carets and draw-ins rest in their final frame.
          disableAnimations: true,
        ),
        child: child!,
      ),
      home: Scaffold(
        body: SingleChildScrollView(
          child: Center(
            child: Padding(
              padding: const EdgeInsets.all(16),
              child: SizedBox(width: 360, child: scene.build()),
            ),
          ),
        ),
      ),
    ),
  );
  await tester.pump();
  final open = scene.open;
  if (open != null) await open(tester);
  await tester.pump(const Duration(milliseconds: 500));
  await expectLater(
    find.byType(MaterialApp),
    matchesGoldenFile('components/${variant.name}_$name.png'),
  );
}
