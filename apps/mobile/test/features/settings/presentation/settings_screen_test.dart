import 'dart:async';

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_riverpod/misc.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';
import 'package:relay/app/router/routes.dart';
import 'package:relay/core/errors/relay_failure.dart';
import 'package:relay/core/l10n/app_localizations.dart';
import 'package:relay/core/ui/theme/app_theme.dart';
import 'package:relay/features/settings/data/settings_repository.dart';
import 'package:relay/features/settings/presentation/screens/settings_screen.dart';

import '../../../support/fakes.dart';
import '../../../support/pump.dart';

void main() {
  List<Override> overrides(FakeSettingsRepository settings) => [
    settingsRepositoryProvider.overrideWithValue(settings),
  ];

  Future<void> pump(
    WidgetTester tester,
    FakeSettingsRepository settings, {
    TextScaler textScaler = TextScaler.noScaling,
  }) async {
    await tester.pumpWidget(
      relayTestApp(
        const SettingsScreen(serverUrl: 'https://relay.example.com'),
        overrides: overrides(settings),
        textScaler: textScaler,
      ),
    );
    await tester.pumpAndSettle();
  }

  testWidgets('settings shows the server read-only', (tester) async {
    await pump(tester, FakeSettingsRepository());

    expect(find.text('Settings'), findsOneWidget);
    expect(find.text('https://relay.example.com'), findsOneWidget);
    expect(find.text('Sign out to change the server.'), findsOneWidget);
    expect(find.byType(TextField), findsNothing);
  });

  testWidgets('technical details expand and show the ids', (tester) async {
    await pump(tester, FakeSettingsRepository());

    await tester.tap(find.text('Technical details'));
    await tester.pumpAndSettle();

    expect(find.text('user-1'), findsOneWidget);
    expect(find.text('device-1'), findsOneWidget);
    expect(find.text('session-1'), findsOneWidget);
  });

  testWidgets('technical details loading shows the loading state', (
    tester,
  ) async {
    final settings = FakeSettingsRepository()..gate = Completer<void>();
    await tester.pumpWidget(
      relayTestApp(const SettingsScreen(), overrides: overrides(settings)),
    );
    await tester.tap(find.text('Technical details'));
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 500));

    expect(find.text('Loading your account'), findsOneWidget);
    expect(find.byType(CircularProgressIndicator), findsOneWidget);

    settings.gate!.complete();
    await tester.pumpAndSettle();
    expect(find.text('user-1'), findsOneWidget);
  });

  testWidgets('technical details error shows mapped text and retries', (
    tester,
  ) async {
    final settings = FakeSettingsRepository()
      ..failure = failure(RelayErrorCode.network);
    await pump(tester, settings);
    await tester.tap(find.text('Technical details'));
    await tester.pumpAndSettle();

    expect(
      find.text(
        'Cannot reach the server. Check the address and your connection.',
      ),
      findsOneWidget,
    );

    settings.failure = null;
    await tester.tap(find.text('Retry'));
    await tester.pumpAndSettle();
    expect(find.text('user-1'), findsOneWidget);
  });

  testWidgets('the licenses row opens licenses', (tester) async {
    final router = GoRouter(
      initialLocation: AppRoutes.settings,
      routes: [
        GoRoute(
          path: AppRoutes.settings,
          name: AppRoutes.settingsName,
          builder: (context, state) => const SettingsScreen(),
          routes: [
            GoRoute(
              path: AppRoutes.licensesSegment,
              name: AppRoutes.licensesName,
              builder: (context, state) => const Text('licenses route'),
            ),
          ],
        ),
      ],
    );
    addTearDown(router.dispose);
    await tester.pumpWidget(
      ProviderScope(
        overrides: overrides(FakeSettingsRepository()),
        child: MaterialApp.router(
          theme: AppTheme.light(),
          localizationsDelegates: AppLocalizations.localizationsDelegates,
          supportedLocales: AppLocalizations.supportedLocales,
          routerConfig: router,
        ),
      ),
    );
    await tester.pumpAndSettle();

    await tester.tap(find.text('Open-source licenses'));
    await tester.pumpAndSettle();

    expect(router.state.uri.path, AppRoutes.licenses);
    expect(find.text('licenses route'), findsOneWidget);
  });

  testWidgets('settings fits at 200% text', (tester) async {
    tester.view.physicalSize = const Size(1080, 2400);
    tester.view.devicePixelRatio = 3;
    addTearDown(tester.view.reset);

    await pump(tester, FakeSettingsRepository(), textScaler: doubleTextScaler);
    await tester.tap(find.text('Technical details'));
    await tester.pumpAndSettle();

    expect(tester.takeException(), isNull);
  });
}
