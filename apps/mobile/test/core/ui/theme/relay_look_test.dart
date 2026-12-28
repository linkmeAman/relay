import 'dart:async';

import 'package:flutter/services.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:relay/app/app.dart';
import 'package:relay/app/bootstrap.dart';
import 'package:relay/app/startup_error_app.dart';
import 'package:relay/core/ui/brand/relay_mark.dart';
import 'package:relay/core/ui/brand/relay_splash.dart';
import 'package:relay/core/ui/theme/app_theme.dart';
import 'package:relay/core/ui/theme/look_controller.dart';
import 'package:relay/core/ui/theme/relay_look.dart';
import 'package:relay/core/ui/tokens/relay_semantic_colors.dart';
import 'package:relay/features/auth/data/auth_repository.dart';
import 'package:relay/services/secure_storage/session_store.dart';

import '../../../support/fakes.dart';

void main() {
  test('stored look names are stable and unknown values use Fresh', () {
    for (final look in RelayLook.values) {
      expect(RelayLook.parse(look.storedName), look);
    }
    expect(RelayLook.parse(null), RelayLook.fresh);
    expect(RelayLook.parse('unknown'), RelayLook.fresh);
  });

  for (final (look, icons) in [
    (RelayLook.fresh, Brightness.dark),
    (RelayLook.sunset, Brightness.light),
    (RelayLook.pop, Brightness.light),
  ]) {
    testWidgets('system icons follow ${look.name}', (tester) async {
      final theme = AppTheme.forLook(look);
      final overlay = AppTheme.overlayFor(theme.colorScheme);
      expect(
        theme.appBarTheme.systemOverlayStyle?.statusBarIconBrightness,
        icons,
      );
      expect(overlay.systemNavigationBarColor, theme.colorScheme.surface);
      expect(overlay.systemNavigationBarIconBrightness, icons);
      expect(overlay.systemNavigationBarContrastEnforced, isFalse);
      expect(overlay.systemStatusBarContrastEnforced, isFalse);
      await tester.pumpWidget(
        MaterialApp(
          theme: theme,
          builder: (context, child) => AnnotatedRegion<SystemUiOverlayStyle>(
            value: overlay,
            child: child!,
          ),
          home: const Scaffold(body: Text('Page')),
        ),
      );
      expect(
        tester
            .widget<AnnotatedRegion<SystemUiOverlayStyle>>(
              find.byType(AnnotatedRegion<SystemUiOverlayStyle>).first,
            )
            .value
            .systemNavigationBarIconBrightness,
        icons,
      );
    });
  }

  for (final look in RelayLook.values) {
    testWidgets('startup splash continues the launch screen for ${look.name}', (
      tester,
    ) async {
      final pending = Completer<AppServices>();
      final colors = AppTheme.forLook(look).extension<RelaySemanticColors>()!;
      await tester.pumpWidget(
        StartupGate(
          look: look,
          bootstrap: () => pending.future,
          appBuilder: (_) => const SizedBox.shrink(),
        ),
      );
      final splash = find.byType(RelaySplash);
      expect(splash, findsOneWidget);
      expect(
        tester
            .widget<ColoredBox>(
              find
                  .descendant(of: splash, matching: find.byType(ColoredBox))
                  .first,
            )
            .color,
        colors.brandSplash,
      );
      final mark = tester.widget<RelayMark>(find.byType(RelayMark));
      expect(mark.color, colors.brandGlyphOnSplash);
      expect(mark.size, RelaySplash.markSize);
      final style = tester
          .widget<AnnotatedRegion<SystemUiOverlayStyle>>(
            find.descendant(
              of: splash,
              matching: find.byType(AnnotatedRegion<SystemUiOverlayStyle>),
            ),
          )
          .value;
      expect(style.statusBarColor, colors.brandSplash);
      expect(style.systemNavigationBarColor, colors.brandSplash);
      expect(style.systemStatusBarContrastEnforced, isFalse);
      expect(style.systemNavigationBarContrastEnforced, isFalse);
      expect(style.statusBarIconBrightness, Brightness.light);
      expect(style.systemNavigationBarIconBrightness, Brightness.light);
      expect(find.byType(CircularProgressIndicator), findsNothing);
      await tester.pump(RelaySplash.defaultStatusDelay);
      expect(find.text('Getting things ready…'), findsOneWidget);
    });
  }

  for (final look in [RelayLook.fresh, RelayLook.sunset]) {
    for (final page in ['app', 'loading', 'error']) {
      testWidgets('$page uses ${look.name} with a dark phone', (tester) async {
        tester.platformDispatcher.platformBrightnessTestValue = Brightness.dark;
        addTearDown(tester.platformDispatcher.clearPlatformBrightnessTestValue);
        final pending = Completer<AppServices>();
        final Widget root = switch (page) {
          'app' => ProviderScope(
            overrides: [
              initialLookProvider.overrideWithValue(look),
              authRepositoryProvider.overrideWithValue(FakeAuthRepository()),
              sessionStoreProvider.overrideWithValue(FakeSessionStore()),
            ],
            child: const RelayApp(),
          ),
          'loading' => StartupGate(
            look: look,
            bootstrap: () => pending.future,
            appBuilder: (_) => const SizedBox.shrink(),
          ),
          _ => StartupErrorApp(look: look, onRetry: () {}),
        };
        await tester.pumpWidget(root);
        await tester.pump();
        final material = tester.widget<MaterialApp>(find.byType(MaterialApp));
        final scheme = AppTheme.forLook(look).colorScheme;
        expect(material.theme!.colorScheme, scheme);
        final regions = find.ancestor(
          of: find.byType(Navigator),
          matching: find.byType(AnnotatedRegion<SystemUiOverlayStyle>),
        );
        expect(regions, findsOneWidget);
        final style = tester
            .widget<AnnotatedRegion<SystemUiOverlayStyle>>(regions)
            .value;
        final icons = look == RelayLook.fresh
            ? Brightness.dark
            : Brightness.light;
        expect(style.statusBarColor, Colors.transparent);
        expect(style.systemNavigationBarColor, scheme.surface);
        expect(style.systemStatusBarContrastEnforced, isFalse);
        expect(style.systemNavigationBarContrastEnforced, isFalse);
        expect(style.statusBarIconBrightness, icons);
        expect(style.systemNavigationBarIconBrightness, icons);
      });
    }
  }
}
