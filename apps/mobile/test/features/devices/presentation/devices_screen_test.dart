import 'dart:async';

import 'package:flutter_riverpod/misc.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:relay/core/errors/relay_failure.dart';
import 'package:relay/features/devices/data/devices_repository.dart';
import 'package:relay/features/devices/presentation/screens/devices_screen.dart';

import '../../../support/fakes.dart';
import '../../../support/pump.dart';

void main() {
  List<Override> overrides(FakeDevicesRepository devices) => [
    devicesRepositoryProvider.overrideWithValue(devices),
  ];

  testWidgets('devices loading shows the loading state', (tester) async {
    final devices = FakeDevicesRepository()..gate = Completer<void>();
    await tester.pumpWidget(
      relayTestApp(const DevicesScreen(), overrides: overrides(devices)),
    );
    await tester.pump();

    expect(find.text('Loading your devices'), findsOneWidget);
    expect(find.byType(CircularProgressIndicator), findsOneWidget);

    devices.gate!.complete();
    await tester.pumpAndSettle();
  });

  testWidgets('devices error shows mapped text and retry', (tester) async {
    final devices = FakeDevicesRepository()
      ..failures['list'] = failure(RelayErrorCode.network);
    await tester.pumpWidget(
      relayTestApp(const DevicesScreen(), overrides: overrides(devices)),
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

  testWidgets('devices show this device badge and revoke others only', (
    tester,
  ) async {
    await tester.pumpWidget(
      relayTestApp(
        const DevicesScreen(),
        overrides: overrides(FakeDevicesRepository()),
      ),
    );
    await tester.pumpAndSettle();

    expect(find.text('Devices'), findsOneWidget);
    expect(find.text('This device'), findsOneWidget);
    expect(find.widgetWithText(FilledButton, 'Revoke'), findsNothing);
    expect(find.text('Revoke'), findsOneWidget);
  });

  testWidgets('revoking another device removes it from the list', (
    tester,
  ) async {
    final devices = FakeDevicesRepository();
    await tester.pumpWidget(
      relayTestApp(const DevicesScreen(), overrides: overrides(devices)),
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

    expect(devices.revokedDeviceId, 'device-2');
    expect(find.text('Old iPhone'), findsNothing);
  });

  testWidgets('cancelling the revoke dialog keeps the device', (tester) async {
    final devices = FakeDevicesRepository();
    await tester.pumpWidget(
      relayTestApp(const DevicesScreen(), overrides: overrides(devices)),
    );
    await tester.pumpAndSettle();

    await tester.tap(find.text('Revoke'));
    await tester.pumpAndSettle();
    await tester.tap(find.widgetWithText(TextButton, 'Cancel'));
    await tester.pumpAndSettle();

    expect(devices.revokeCalls, 0);
    expect(find.text('Old iPhone'), findsOneWidget);
  });

  testWidgets('devices fit at 200% text', (tester) async {
    tester.view.physicalSize = const Size(1080, 2400);
    tester.view.devicePixelRatio = 3;
    addTearDown(tester.view.reset);

    await tester.pumpWidget(
      relayTestApp(
        const DevicesScreen(),
        overrides: overrides(FakeDevicesRepository()),
        textScaler: doubleTextScaler,
      ),
    );
    await tester.pumpAndSettle();

    expect(tester.takeException(), isNull);
  });

  testWidgets('an empty device list shows the empty state', (tester) async {
    final devices = FakeDevicesRepository()..deviceList = const [];
    await tester.pumpWidget(
      relayTestApp(const DevicesScreen(), overrides: overrides(devices)),
    );
    await tester.pumpAndSettle();

    expect(find.text('No active devices.'), findsOneWidget);
  });
}
