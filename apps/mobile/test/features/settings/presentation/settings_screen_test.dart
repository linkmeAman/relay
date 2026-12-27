import 'package:relay/core/ui/theme/relay_look.dart';

import 'dart:async';

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_riverpod/misc.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';
import 'package:relay/app/router/routes.dart';
import 'package:relay/core/errors/relay_failure.dart';
import 'package:relay/core/l10n/app_localizations.dart';
import 'package:relay/core/ui/components/relay_banner.dart';
import 'package:relay/core/ui/components/relay_settings_row.dart';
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
    expect(find.text('relay.example.com'), findsOneWidget);
    expect(find.text('Sign out to change the server.'), findsOneWidget);
    expect(find.byType(TextField), findsNothing);
  });

  testWidgets('the server row shows host and port and cannot be tapped', (
    tester,
  ) async {
    await tester.pumpWidget(
      relayTestApp(
        const SettingsScreen(serverUrl: 'http://192.168.1.46:8080'),
        overrides: overrides(FakeSettingsRepository()),
      ),
    );
    await tester.pumpAndSettle();

    expect(find.text('Server'), findsOneWidget);
    final row = tester.widget<RelaySettingsRow>(
      find.widgetWithText(RelaySettingsRow, '192.168.1.46:8080'),
    );
    expect(row.onTap, isNull);
    expect(row.subtitle, 'Sign out to change the server.');
  });

  testWidgets('no saved server shows that none is set', (tester) async {
    await tester.pumpWidget(
      relayTestApp(
        const SettingsScreen(),
        overrides: overrides(FakeSettingsRepository()),
      ),
    );
    await tester.pumpAndSettle();

    expect(find.text('No server set'), findsOneWidget);
  });

  testWidgets('about shows the version with the dev fallback', (tester) async {
    await pump(tester, FakeSettingsRepository());

    expect(find.text('About'), findsOneWidget);
    expect(find.text('Version dev'), findsOneWidget);
  });

  testWidgets('technical details start collapsed and load only when opened', (
    tester,
  ) async {
    final settings = FakeSettingsRepository();
    await pump(tester, settings);

    expect(find.text('user-1'), findsNothing);
    expect(settings.calls, 0);

    await tester.tap(find.text('Technical details'));
    await tester.pumpAndSettle();
    expect(settings.calls, 1);
    expect(find.text('user-1'), findsOneWidget);

    await tester.tap(find.text('Technical details'));
    await tester.pumpAndSettle();
    expect(find.text('user-1'), findsNothing);
  });

  testWidgets('technical details tell screen readers they expand', (
    tester,
  ) async {
    final handle = tester.ensureSemantics();
    await pump(tester, FakeSettingsRepository());

    final row = find.ancestor(
      of: find.text('Technical details'),
      matching: find.byType(Semantics),
    );
    expect(
      tester.getSemantics(row.first),
      matchesSemantics(
        label: 'Technical details',
        isButton: true,
        hasTapAction: true,
        hasExpandedState: true,
        isExpanded: false,
        hasFocusAction: true,
        isFocusable: true,
      ),
    );
    handle.dispose();
  });

  testWidgets('a non-retryable technical details error offers no retry', (
    tester,
  ) async {
    final settings = FakeSettingsRepository()
      ..failure = failure(RelayErrorCode.unauthorized);
    await pump(tester, settings);
    await tester.tap(find.text('Technical details'));
    await tester.pumpAndSettle();

    expect(find.byType(RelayBanner), findsOneWidget);
    expect(find.text('Retry'), findsNothing);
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
    await tester.ensureVisible(find.text('Retry'));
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
          theme: AppTheme.forLook(RelayLook.fresh),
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

  testWidgets('Blocked people has a row of its own', (tester) async {
    await pump(tester, FakeSettingsRepository());

    expect(find.text('Privacy'), findsOneWidget);
    final row = tester.widget<RelaySettingsRow>(
      find.widgetWithText(RelaySettingsRow, 'Blocked people'),
    );
    expect(row.chevron, isTrue);
    expect(row.onTap, isNotNull);
  });

  testWidgets('deleting the account comes last, apart from the rest', (
    tester,
  ) async {
    await pump(tester, FakeSettingsRepository());

    final tops = [
      for (final text in [
        'Look',
        'Privacy',
        'Server',
        'About',
        'Account',
        'Delete account',
      ])
        tester.getTopLeft(find.text(text)).dy,
    ];
    expect(tops, [...tops]..sort());
  });

  testWidgets('settings fits at 200% text', (tester) async {
    tester.view.physicalSize = const Size(1080, 2400);
    tester.view.devicePixelRatio = 3;
    addTearDown(tester.view.reset);

    await pump(tester, FakeSettingsRepository(), textScaler: doubleTextScaler);
    await tester.ensureVisible(find.text('Technical details'));
    await tester.tap(find.text('Technical details'));
    await tester.pumpAndSettle();
    expect(find.text('user-1'), findsOneWidget);

    expect(tester.takeException(), isNull);
  });

  testWidgets('settings fits a phone 320 dp wide at 200% text', (tester) async {
    tester.view.physicalSize = const Size(320, 568);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);

    await pump(tester, FakeSettingsRepository(), textScaler: doubleTextScaler);

    expect(tester.takeException(), isNull);
  });
}
