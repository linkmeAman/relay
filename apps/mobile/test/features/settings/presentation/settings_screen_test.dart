import 'dart:async';

import 'package:flutter_riverpod/misc.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:relay/core/errors/relay_failure.dart';
import 'package:relay/features/settings/data/account_repository.dart';
import 'package:relay/features/settings/presentation/screens/settings_screen.dart';
import 'package:relay/services/secure_storage/session_store.dart';

import '../../../support/fakes.dart';
import '../../../support/pump.dart';

void main() {
  List<Override> overrides(FakeAccountRepository account) => [
    accountRepositoryProvider.overrideWithValue(account),
    sessionStoreProvider.overrideWithValue(FakeSessionStore()),
  ];

  testWidgets('settings loading shows the loading state', (tester) async {
    final account = FakeAccountRepository()..gate = Completer<void>();
    await tester.pumpWidget(
      relayTestApp(
        Scaffold(body: SettingsScreen()),
        overrides: overrides(account),
      ),
    );
    await tester.pump();

    expect(find.text('Loading your account'), findsOneWidget);
    expect(find.byType(CircularProgressIndicator), findsOneWidget);

    account.gate!.complete();
    await tester.pumpAndSettle();
  });

  testWidgets('settings error shows mapped text and retry', (tester) async {
    final account = FakeAccountRepository()
      ..failures['whoami'] = failure(RelayErrorCode.network);
    await tester.pumpWidget(
      relayTestApp(
        Scaffold(body: SettingsScreen()),
        overrides: overrides(account),
      ),
    );
    await tester.pumpAndSettle();

    expect(
      find.text(
        'Cannot reach the server. Check the address and your connection.',
      ),
      findsOneWidget,
    );
    expect(find.widgetWithText(FilledButton, 'Retry'), findsOneWidget);
  });

  testWidgets('settings data shows ids, this device badge and revoke others', (
    tester,
  ) async {
    final account = FakeAccountRepository();
    await tester.pumpWidget(
      relayTestApp(
        Scaffold(body: SettingsScreen()),
        overrides: overrides(account),
      ),
    );
    await tester.pumpAndSettle();

    await tester.tap(find.text('Technical details'));
    await tester.pumpAndSettle();
    expect(find.text('user-1'), findsOneWidget);
    expect(find.text('device-1'), findsOneWidget);
    expect(find.text('session-1'), findsOneWidget);
    expect(find.text('This device'), findsOneWidget);
    expect(find.widgetWithText(FilledButton, 'Revoke'), findsNothing);
    expect(find.text('Revoke'), findsOneWidget);
  });

  testWidgets('revoking another device removes it from the list', (
    tester,
  ) async {
    final account = FakeAccountRepository();
    await tester.pumpWidget(
      relayTestApp(
        Scaffold(body: SettingsScreen()),
        overrides: overrides(account),
      ),
    );
    await tester.pumpAndSettle();

    await tester.tap(find.text('Revoke'));
    await tester.pumpAndSettle();
    expect(find.text('Revoke device?'), findsOneWidget);

    await tester.tap(
      find.descendant(
        of: find.byType(AlertDialog),
        matching: find.widgetWithText(TextButton, 'Revoke'),
      ),
    );
    await tester.pumpAndSettle();

    expect(account.revokedDeviceId, 'device-2');
    expect(find.text('Old iPhone'), findsNothing);
  });

  testWidgets('lookup not found shows the empty state', (tester) async {
    final account = FakeAccountRepository()
      ..failures['lookup'] = failure(RelayErrorCode.notFound);
    await tester.pumpWidget(
      relayTestApp(
        Scaffold(body: SettingsScreen()),
        overrides: overrides(account),
      ),
    );
    await tester.pumpAndSettle();

    await tester.enterText(
      find.widgetWithText(TextField, 'Handle').last,
      'nobody',
    );
    await tester.tap(find.byTooltip('Look up'));
    await tester.pumpAndSettle();

    expect(find.text('No user matches that handle.'), findsOneWidget);
  });

  testWidgets('settings fits at 200% text', (tester) async {
    tester.view.physicalSize = const Size(1080, 2400);
    tester.view.devicePixelRatio = 3;
    addTearDown(tester.view.reset);

    await tester.pumpWidget(
      relayTestApp(
        Scaffold(body: SettingsScreen()),
        overrides: overrides(FakeAccountRepository()),
        textScaler: doubleTextScaler,
      ),
    );
    await tester.pumpAndSettle();

    expect(tester.takeException(), isNull);
  });

  testWidgets('settings empty device list shows the empty state', (
    tester,
  ) async {
    final account = FakeAccountRepository()..deviceList = const [];
    await tester.pumpWidget(
      relayTestApp(
        Scaffold(body: SettingsScreen()),
        overrides: overrides(account),
      ),
    );
    await tester.pumpAndSettle();

    expect(find.text('No active devices.'), findsOneWidget);
  });

  testWidgets('sign out action invokes onSignOut callback', (tester) async {
    var signedOut = false;
    await tester.pumpWidget(
      relayTestApp(
        Scaffold(body: SettingsScreen(onSignOut: () => signedOut = true)),
        overrides: overrides(FakeAccountRepository()),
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
}
