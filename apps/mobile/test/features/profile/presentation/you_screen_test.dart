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
import 'package:relay/features/profile/data/profile_repository.dart';
import 'package:relay/features/profile/presentation/screens/you_screen.dart';

import '../../../support/fakes.dart';
import '../../../support/pump.dart';

List<Override> _overrides(FakeProfileRepository profile) => [
  profileRepositoryProvider.overrideWithValue(profile),
];

/// Pumps You inside a router with stand-ins for its two drill-downs.
Future<GoRouter> _pumpRouted(WidgetTester tester) async {
  final router = GoRouter(
    initialLocation: AppRoutes.you,
    routes: [
      GoRoute(
        path: AppRoutes.you,
        name: AppRoutes.youName,
        builder: (context, state) => const YouScreen(),
        routes: [
          GoRoute(
            path: AppRoutes.devicesSegment,
            name: AppRoutes.devicesName,
            builder: (context, state) => const Text('devices route'),
          ),
          GoRoute(
            path: AppRoutes.settingsSegment,
            name: AppRoutes.settingsName,
            builder: (context, state) => const Text('settings route'),
          ),
        ],
      ),
    ],
  );
  addTearDown(router.dispose);
  await tester.pumpWidget(
    ProviderScope(
      overrides: _overrides(FakeProfileRepository()),
      child: MaterialApp.router(
        theme: AppTheme.light(),
        localizationsDelegates: AppLocalizations.localizationsDelegates,
        supportedLocales: AppLocalizations.supportedLocales,
        routerConfig: router,
      ),
    ),
  );
  await tester.pumpAndSettle();
  return router;
}

void main() {
  testWidgets('you shows the handle and email from me', (tester) async {
    await tester.pumpWidget(
      relayTestApp(
        const YouScreen(),
        overrides: _overrides(FakeProfileRepository()),
      ),
    );
    await tester.pumpAndSettle();

    expect(find.text('You'), findsOneWidget);
    expect(find.text('@alice'), findsOneWidget);
    expect(find.text('alice@example.com'), findsOneWidget);
    expect(find.text('Devices'), findsOneWidget);
    expect(find.text('Settings'), findsOneWidget);
  });

  testWidgets('you loading shows the loading state with usable rows', (
    tester,
  ) async {
    final profile = FakeProfileRepository()..gate = Completer<void>();
    await tester.pumpWidget(
      relayTestApp(const YouScreen(), overrides: _overrides(profile)),
    );
    await tester.pump();

    expect(find.text('Loading your account'), findsOneWidget);
    expect(find.byType(CircularProgressIndicator), findsOneWidget);
    expect(find.text('Devices'), findsOneWidget);

    profile.gate!.complete();
    await tester.pumpAndSettle();
  });

  testWidgets('you error shows mapped text and retries', (tester) async {
    final profile = FakeProfileRepository()
      ..failure = failure(RelayErrorCode.network);
    await tester.pumpWidget(
      relayTestApp(const YouScreen(), overrides: _overrides(profile)),
    );
    await tester.pumpAndSettle();

    expect(
      find.text(
        'Cannot reach the server. Check the address and your connection.',
      ),
      findsOneWidget,
    );
    expect(find.text('Settings'), findsOneWidget);

    profile.failure = null;
    await tester.tap(find.text('Retry'));
    await tester.pumpAndSettle();

    expect(profile.meCalls, 2);
    expect(find.text('@alice'), findsOneWidget);
  });

  testWidgets('the devices row opens devices', (tester) async {
    final router = await _pumpRouted(tester);

    await tester.tap(find.text('Devices'));
    await tester.pumpAndSettle();

    expect(router.state.uri.path, AppRoutes.devices);
    expect(find.text('devices route'), findsOneWidget);
  });

  testWidgets('the settings row opens settings', (tester) async {
    final router = await _pumpRouted(tester);

    await tester.tap(find.text('Settings'));
    await tester.pumpAndSettle();

    expect(router.state.uri.path, AppRoutes.settings);
    expect(find.text('settings route'), findsOneWidget);
  });

  testWidgets('sign out action invokes onSignOut callback', (tester) async {
    var signedOut = false;
    await tester.pumpWidget(
      relayTestApp(
        YouScreen(onSignOut: () => signedOut = true),
        overrides: _overrides(FakeProfileRepository()),
      ),
    );
    await tester.pumpAndSettle();

    await tester.ensureVisible(find.text('Sign out'));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Sign out'));
    await tester.pumpAndSettle();
    expect(find.text('Sign out?'), findsOneWidget);

    await tester.tap(
      find.descendant(
        of: find.byType(AlertDialog),
        matching: find.widgetWithText(TextButton, 'Sign out'),
      ),
    );
    await tester.pumpAndSettle();

    expect(signedOut, isTrue);
  });

  testWidgets('cancelling sign out does nothing', (tester) async {
    var signedOut = false;
    await tester.pumpWidget(
      relayTestApp(
        YouScreen(onSignOut: () => signedOut = true),
        overrides: _overrides(FakeProfileRepository()),
      ),
    );
    await tester.pumpAndSettle();

    await tester.ensureVisible(find.text('Sign out'));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Sign out'));
    await tester.pumpAndSettle();
    await tester.tap(find.widgetWithText(TextButton, 'Cancel'));
    await tester.pumpAndSettle();

    expect(signedOut, isFalse);
    expect(find.text('Sign out?'), findsNothing);
  });

  testWidgets('you fits at 200% text', (tester) async {
    tester.view.physicalSize = const Size(1080, 2400);
    tester.view.devicePixelRatio = 3;
    addTearDown(tester.view.reset);

    await tester.pumpWidget(
      relayTestApp(
        YouScreen(onSignOut: () {}),
        overrides: _overrides(FakeProfileRepository()),
        textScaler: doubleTextScaler,
      ),
    );
    await tester.pumpAndSettle();

    expect(tester.takeException(), isNull);
  });
}
