import 'dart:async';

import 'package:flutter/rendering.dart';
import 'package:flutter_riverpod/misc.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:intl/date_symbol_data_local.dart';
import 'package:material_ui/material_ui.dart';
import 'package:relay/core/errors/relay_failure.dart';
import 'package:relay/core/ui/components/relay_button.dart';
import 'package:relay/core/ui/components/relay_error_view.dart';
import 'package:relay/core/ui/components/relay_settings_row.dart';
import 'package:relay/features/devices/data/device_models.dart';
import 'package:relay/features/devices/data/devices_repository.dart';
import 'package:relay/features/devices/presentation/screens/devices_screen.dart';
import 'package:relay/features/devices/presentation/widgets/device_slots.dart';

import '../../../core/ui/goldens/golden_harness.dart';
import '../../../support/fakes.dart';
import '../../../support/pump.dart';

void main() {
  setUpAll(() async {
    await initializeDateFormatting('en');
    // Where "Sign out" goes depends on the width of the real letters.
    await loadGoldenFonts();
  });

  List<Override> overrides(FakeDevicesRepository devices) => [
    devicesRepositoryProvider.overrideWithValue(devices),
  ];

  Future<void> pumpDevices(
    WidgetTester tester,
    FakeDevicesRepository devices, {
    TextScaler textScaler = TextScaler.noScaling,
    bool alwaysUse24HourFormat = false,
  }) async {
    await tester.pumpWidget(
      relayTestApp(
        const DevicesScreen(),
        overrides: overrides(devices),
        textScaler: textScaler,
        alwaysUse24HourFormat: alwaysUse24HourFormat,
      ),
    );
    await tester.pumpAndSettle();
  }

  Finder rowOf(String label) => find.ancestor(
    of: find.text(label),
    matching: find.byType(RelaySettingsRow),
  );

  Finder confirmButton() => find.descendant(
    of: find.byType(AlertDialog),
    matching: find.widgetWithText(RelayButton, 'Sign out'),
  );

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
    expect(find.widgetWithText(RelayButton, 'Retry'), findsOneWidget);
  });

  testWidgets('devices error is an error view whose retry reloads', (
    tester,
  ) async {
    final devices = FakeDevicesRepository()
      ..failures['list'] = failure(RelayErrorCode.network);
    await pumpDevices(tester, devices);

    expect(find.byType(RelayErrorView), findsOneWidget);

    devices.failures.remove('list');
    await tester.tap(find.widgetWithText(RelayButton, 'Retry'));
    await tester.pumpAndSettle();

    expect(find.byType(RelayErrorView), findsNothing);
    expect(find.text('Old iPhone'), findsOneWidget);
  });

  testWidgets('a non-retryable devices error offers no retry', (tester) async {
    final devices = FakeDevicesRepository()
      ..failures['list'] = failure(RelayErrorCode.unauthorized);
    await pumpDevices(tester, devices);

    expect(find.byType(RelayErrorView), findsOneWidget);
    expect(find.text('Retry'), findsNothing);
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
    expect(find.widgetWithText(FilledButton, 'Sign out'), findsNothing);
    expect(find.text('Sign out'), findsOneWidget);
  });

  testWidgets('this device shows active now and cannot be signed out here', (
    tester,
  ) async {
    await pumpDevices(tester, FakeDevicesRepository());

    final current = rowOf('This phone');
    expect(
      find.descendant(of: current, matching: find.text('Active now')),
      findsOneWidget,
    );
    expect(
      find.descendant(of: current, matching: find.byType(RelayButton)),
      findsNothing,
    );
    expect(
      find.descendant(
        of: current,
        matching: find.byIcon(Icons.phone_android_rounded),
      ),
      findsOneWidget,
    );
    expect(
      find.descendant(
        of: rowOf('Old iPhone'),
        matching: find.widgetWithText(RelayButton, 'Sign out'),
      ),
      findsOneWidget,
    );
  });

  testWidgets('other devices show when they were last active', (tester) async {
    await pumpDevices(tester, FakeDevicesRepository());

    expect(find.text('Other devices'), findsOneWidget);
    expect(find.text('Last active Mar 3, 2020'), findsOneWidget);
    expect(
      find.descendant(
        of: rowOf('Old iPhone'),
        matching: find.byIcon(Icons.phone_iphone_rounded),
      ),
      findsOneWidget,
    );
  });

  for (final (use24Hour, time) in [(true, '20:15'), (false, '8:15\u202fPM')]) {
    final clock = use24Hour ? '24-hour' : '12-hour';
    testWidgets('last active today shows the time on a $clock phone', (
      tester,
    ) async {
      final now = DateTime.now();
      final devices = FakeDevicesRepository()
        ..deviceList = [
          RelayDevice(
            id: 'device-2',
            platform: 'ios',
            name: 'Old iPhone',
            lastSeenAt: DateTime(now.year, now.month, now.day, 20, 15),
          ),
        ];
      await pumpDevices(tester, devices, alwaysUse24HourFormat: use24Hour);

      expect(find.text('Last active $time'), findsOneWidget);
    });
  }

  testWidgets('last active falls back to when the device signed in', (
    tester,
  ) async {
    final devices = FakeDevicesRepository()
      ..deviceList = [
        const RelayDevice(
          id: 'device-1',
          platform: 'android',
          name: 'This phone',
          current: true,
        ),
        RelayDevice(
          id: 'device-3',
          platform: 'android',
          name: 'Tablet',
          createdAt: DateTime.utc(2020, 1, 2, 12),
        ),
      ];
    await pumpDevices(tester, devices);

    expect(find.text('Last active Jan 2, 2020'), findsOneWidget);
  });

  testWidgets('the intro counts devices with a plural', (tester) async {
    await pumpDevices(tester, FakeDevicesRepository());

    expect(
      find.text("You're signed in on 2 devices. Relay allows up to 5."),
      findsOneWidget,
    );
  });

  testWidgets('one device uses the singular and the only-device message', (
    tester,
  ) async {
    final devices = FakeDevicesRepository()
      ..deviceList = const [
        RelayDevice(
          id: 'device-1',
          platform: 'android',
          name: 'This phone',
          current: true,
        ),
      ];
    await pumpDevices(tester, devices);

    expect(
      find.text("You're signed in on 1 device. Relay allows up to 5."),
      findsOneWidget,
    );
    expect(
      find.text(
        "No other devices. Sign in on another phone and it'll show up here.",
      ),
      findsOneWidget,
    );
    expect(find.text('Sign out'), findsNothing);
  });

  testWidgets('one of five segments is filled for each device', (tester) async {
    await pumpDevices(tester, FakeDevicesRepository());

    final segments = find.descendant(
      of: find.descendant(
        of: find.byType(DeviceSlots),
        matching: find.byType(Row),
      ),
      matching: find.byType(Container),
    );
    final filled = [
      for (final segment in tester.widgetList<Container>(segments))
        (segment.decoration! as BoxDecoration).color != null,
    ];
    expect(filled, [true, true, false, false, false]);
  });

  testWidgets('the page fits a phone 320 dp wide at 200% text', (tester) async {
    tester.view.physicalSize = const Size(320, 568);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    await pumpDevices(
      tester,
      FakeDevicesRepository(),
      textScaler: doubleTextScaler,
    );
    expect(tester.takeException(), isNull);
  });

  group('Sign out on a phone 360 dp wide', () {
    Future<void> pumpPhone(
      WidgetTester tester,
      List<RelayDevice> others, {
      TextScaler textScaler = TextScaler.noScaling,
    }) async {
      tester.view.physicalSize = const Size(360, 1200);
      tester.view.devicePixelRatio = 1;
      addTearDown(tester.view.reset);
      await pumpDevices(
        tester,
        FakeDevicesRepository()..deviceList = others,
        textScaler: textScaler,
      );
      expect(tester.takeException(), isNull);
    }

    RelayDevice device(String name, DateTime? lastSeenAt) => RelayDevice(
      id: name,
      platform: 'android',
      name: name,
      lastSeenAt: lastSeenAt,
    );

    testWidgets('is beside a text that leaves it room', (tester) async {
      await pumpPhone(tester, [device('Tablet', null)]);

      expect(
        find.descendant(
          of: rowOf('Tablet'),
          matching: find.widgetWithText(RelayButton, 'Sign out'),
        ),
        findsOneWidget,
      );
    });

    testWidgets('is below the text in every row when one has no room', (
      tester,
    ) async {
      await pumpPhone(tester, [
        device('Tablet', null),
        device('Old phone', DateTime(2020, 11, 21, 12)),
      ]);

      const lastUse = 'Last active Nov 21, 2020';
      for (final (index, text) in [(0, 'Tablet'), (1, lastUse)]) {
        expect(
          tester.getTopLeft(find.byType(RelayButton).at(index)).dy,
          greaterThan(tester.getBottomLeft(find.text(text)).dy),
        );
      }
      // The last use is whole, and on one line.
      final paragraph = tester.renderObject<RenderParagraph>(
        find.text(lastUse),
      );
      expect(paragraph.didExceedMaxLines, isFalse);
      expect(paragraph.size.height, lessThan(30));
    });

    testWidgets('is below the whole text at 200% text', (tester) async {
      await pumpPhone(tester, [
        device('Old phone', DateTime(2020, 11, 21, 12)),
      ], textScaler: doubleTextScaler);

      expect(
        tester.getTopLeft(find.byType(RelayButton)).dy,
        greaterThan(
          tester.getBottomLeft(find.text('Last active Nov 21, 2020')).dy,
        ),
      );
    });
  });

  testWidgets('revoking another device removes it from the list', (
    tester,
  ) async {
    final devices = FakeDevicesRepository();
    await tester.pumpWidget(
      relayTestApp(const DevicesScreen(), overrides: overrides(devices)),
    );
    await tester.pumpAndSettle();

    await tester.tap(find.text('Sign out'));
    await tester.pumpAndSettle();
    expect(find.text('Sign out Old iPhone?'), findsOneWidget);

    await tester.tap(confirmButton());
    await tester.pumpAndSettle();

    expect(devices.revokedDeviceId, 'device-2');
    expect(find.text('Old iPhone'), findsNothing);
  });

  testWidgets('the revoke confirmation explains what happens', (tester) async {
    final devices = FakeDevicesRepository();
    await pumpDevices(tester, devices);

    await tester.tap(find.text('Sign out'));
    await tester.pumpAndSettle();

    expect(
      find.text(
        'That device will be signed out right away and will need the '
        'password to sign back in.',
      ),
      findsOneWidget,
    );
    expect(devices.revokeCalls, 0);
  });

  testWidgets('a signed-out row animates out, then the snackbar confirms', (
    tester,
  ) async {
    final devices = FakeDevicesRepository();
    await pumpDevices(tester, devices);

    await tester.tap(find.text('Sign out'));
    await tester.pumpAndSettle();
    await tester.tap(confirmButton());
    await tester.pump();
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 50));

    expect(find.text('Old iPhone'), findsOneWidget);

    await tester.pumpAndSettle();
    expect(find.text('Old iPhone'), findsNothing);
    expect(find.text('Old iPhone signed out.'), findsOneWidget);
    expect(
      find.text(
        "No other devices. Sign in on another phone and it'll show up here.",
      ),
      findsOneWidget,
    );
  });

  testWidgets('a failed revoke keeps the row and shows the mapped error', (
    tester,
  ) async {
    final devices = FakeDevicesRepository()
      ..failures['revoke'] = failure(RelayErrorCode.network);
    await pumpDevices(tester, devices);

    await tester.tap(find.text('Sign out'));
    await tester.pumpAndSettle();
    await tester.tap(confirmButton());
    await tester.pumpAndSettle();

    expect(devices.revokeCalls, 1);
    expect(find.text('Old iPhone'), findsOneWidget);
    expect(
      find.descendant(
        of: find.byType(SnackBar),
        matching: find.text(
          'Cannot reach the server. Check the address and your connection.',
        ),
      ),
      findsOneWidget,
    );
  });

  testWidgets('cancelling the revoke dialog keeps the device', (tester) async {
    final devices = FakeDevicesRepository();
    await tester.pumpWidget(
      relayTestApp(const DevicesScreen(), overrides: overrides(devices)),
    );
    await tester.pumpAndSettle();

    await tester.tap(find.text('Sign out'));
    await tester.pumpAndSettle();
    await tester.tap(find.widgetWithText(RelayButton, 'Cancel'));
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

  testWidgets('sign out stays reachable at 200% text', (tester) async {
    tester.view.physicalSize = const Size(1080, 2400);
    tester.view.devicePixelRatio = 3;
    addTearDown(tester.view.reset);

    await pumpDevices(
      tester,
      FakeDevicesRepository(),
      textScaler: doubleTextScaler,
    );
    await tester.ensureVisible(find.widgetWithText(RelayButton, 'Sign out'));
    await tester.pumpAndSettle();
    await tester.tap(find.widgetWithText(RelayButton, 'Sign out'));
    await tester.pumpAndSettle();

    expect(find.text('Sign out Old iPhone?'), findsOneWidget);
    expect(tester.takeException(), isNull);
  });

  testWidgets('the devices error fits at 200% text', (tester) async {
    tester.view.physicalSize = const Size(1080, 2400);
    tester.view.devicePixelRatio = 3;
    addTearDown(tester.view.reset);

    final devices = FakeDevicesRepository()
      ..failures['list'] = failure(RelayErrorCode.network);
    await pumpDevices(tester, devices, textScaler: doubleTextScaler);

    expect(find.byType(RelayErrorView), findsOneWidget);
    expect(tester.takeException(), isNull);
  });

  testWidgets('an empty device list shows the empty state', (tester) async {
    final devices = FakeDevicesRepository()..deviceList = const [];
    await tester.pumpWidget(
      relayTestApp(const DevicesScreen(), overrides: overrides(devices)),
    );
    await tester.pumpAndSettle();

    expect(
      find.text(
        "No other devices. Sign in on another phone and it'll show up here.",
      ),
      findsOneWidget,
    );
  });

  testWidgets('a revoking row disables its sign-out action until completion', (
    tester,
  ) async {
    final gate = Completer<void>();
    final devices = _GatedRevokeDevicesRepository(gate);
    await pumpDevices(tester, devices);

    await tester.tap(find.text('Sign out'));
    await tester.pumpAndSettle();
    await tester.tap(confirmButton());
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 300));

    expect(devices.revokeCalls, 1);
    final rowButton = find.descendant(
      of: rowOf('Old iPhone'),
      matching: find.byType(RelayButton),
    );
    final button = tester.widget<RelayButton>(rowButton);
    expect(button.loading, isTrue);
    expect(button.onPressed, isNull);

    // Tapping the disabled button while in flight cannot open a second dialog.
    await tester.tap(rowButton, warnIfMissed: false);
    await tester.pump();
    expect(find.byType(AlertDialog), findsNothing);
    expect(devices.revokeCalls, 1);

    gate.complete();
    await tester.pumpAndSettle();
    expect(find.text('Old iPhone signed out.'), findsOneWidget);
  });
}

class _GatedRevokeDevicesRepository extends FakeDevicesRepository {
  _GatedRevokeDevicesRepository(this.revokeGate);

  final Completer<void> revokeGate;

  @override
  Future<void> revoke(String deviceId) async {
    revokeCalls += 1;
    revokedDeviceId = deviceId;
    await revokeGate.future;
    deviceList = deviceList.where((device) => device.id != deviceId).toList();
  }
}
