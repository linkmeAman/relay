import 'dart:async';

import 'package:flutter/services.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:relay/app/app.dart';
import 'package:relay/app/bootstrap.dart';
import 'package:relay/app/startup_error_app.dart';
import 'package:relay/core/ui/theme/app_theme.dart';
import 'package:relay/core/ui/theme/relay_look.dart';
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
      expect(overlay.systemNavigationBarIconBrightness, icons);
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

  for (final look in [RelayLook.fresh, RelayLook.sunset]) {
    for (final page in ['app', 'loading', 'error']) {
      testWidgets('$page uses ${look.name} with a dark phone', (tester) async {
        tester.platformDispatcher.platformBrightnessTestValue = Brightness.dark;
        addTearDown(tester.platformDispatcher.clearPlatformBrightnessTestValue);
        final pending = Completer<AppServices>();
        final Widget root = switch (page) {
          'app' => ProviderScope(
            overrides: [
              authRepositoryProvider.overrideWithValue(FakeAuthRepository()),
              sessionStoreProvider.overrideWithValue(FakeSessionStore()),
            ],
            child: RelayApp(look: look),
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
        expect(style.statusBarIconBrightness, icons);
        expect(style.systemNavigationBarIconBrightness, icons);
      });
    }
  }
}
