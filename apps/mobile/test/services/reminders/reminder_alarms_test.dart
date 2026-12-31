import 'dart:io';

import 'package:flutter/services.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:relay/services/reminders/reminder_alarms.dart';

void main() {
  TestWidgetsFlutterBinding.ensureInitialized();
  const channel = MethodChannel('relay/reminders');
  final messenger =
      TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger;
  late ReminderAlarms alarms;
  final calls = <MethodCall>[];
  void answer(Object? Function(MethodCall) f) =>
      messenger.setMockMethodCallHandler(channel, (call) async {
        calls.add(call);
        return f(call);
      });
  // What Android sends for a tap while the app runs.
  Future<void> tap() async {
    await messenger.handlePlatformMessage(
      channel.name,
      channel.codec.encodeMethodCall(const MethodCall('opened')),
      (_) {},
    );
    await pumpEventQueue();
  }

  setUp(() {
    calls.clear();
    alarms = reminderAlarmsFor(TargetPlatform.android);
  });
  tearDown(() => messenger.setMockMethodCallHandler(channel, null));

  final alarm = ReminderAlarm(
    id: 'abcdefghjk',
    at: DateTime.utc(2027, 1, 2, 3),
    text: 'Buy milk',
  );

  test('sync sends the account and all alarms with instants', () async {
    answer((_) => true);
    expect(await alarms.sync('user', [alarm]), isTrue);
    expect(calls.single.method, 'sync');
    expect(calls.single.arguments, {
      'account': 'user',
      'items': [
        {
          'id': 'abcdefghjk',
          'at': DateTime.utc(2027, 1, 2, 3).millisecondsSinceEpoch,
          'text': 'Buy milk',
        },
      ],
    });
    expect(await alarms.sync('user', const []), isTrue);
    expect((calls.last.arguments as Map)['items'], isEmpty);
    expect(await alarms.clear(), isTrue);
    expect(calls.last.method, 'clear');
  });

  test('maps permission answers; unknown ones are denied', () async {
    for (final value in ReminderPermission.values) {
      answer((_) => value.name);
      expect(await alarms.permission(), value);
      expect(
        await alarms.requestPermission(),
        value == ReminderPermission.granted,
      );
    }
    for (final value in [null, 'other', 1, true]) {
      answer((_) => value);
      expect(await alarms.permission(), ReminderPermission.denied);
      expect(await alarms.requestPermission(), isFalse);
    }
  });

  test('platform errors and an absent handler are safe', () async {
    Future<void> check() async {
      expect(await alarms.sync('user', [alarm]), isFalse);
      expect(await alarms.clear(), isFalse);
      expect(await alarms.permission(), ReminderPermission.denied);
      expect(await alarms.requestPermission(), isFalse);
      expect(await alarms.openSettings(), isFalse);
      expect(await alarms.takeOpened(), isNull);
    }

    answer((_) => throw PlatformException(code: 'reminders_failed'));
    await check();
    messenger.setMockMethodCallHandler(channel, null);
    await check();
  });

  test('opens the settings and takes the tapped reminder', () async {
    answer((call) => call.method == 'openSettings' ? true : 'abcdefghjk');
    expect(await alarms.openSettings(), isTrue);
    expect(await alarms.takeOpened(), 'abcdefghjk');
    expect(calls.map((call) => call.method), ['openSettings', 'takeOpened']);
  });

  test('a tap while running arrives once, for one listener or more', () async {
    String? waiting = 'abcdefghjk';
    answer((_) {
      final id = waiting;
      waiting = null;
      return id;
    });
    final first = <String>[];
    final second = <String>[];
    final subscriptions = [
      alarms.opened.listen(first.add),
      alarms.opened.listen(second.add),
    ];
    await tap();
    await tap();
    expect(first, ['abcdefghjk']);
    expect(second, ['abcdefghjk']);
    expect(await alarms.takeOpened(), isNull);
    for (final subscription in subscriptions) {
      await subscription.cancel();
    }
  });

  test('without a listener a tap waits for takeOpened', () async {
    answer((_) => 'abcdefghjk');
    final events = <String>[];
    final subscription = alarms.opened.listen(events.add);
    await subscription.cancel();
    await tap();
    expect(calls, isEmpty);
    expect(events, isEmpty);
    expect(await alarms.takeOpened(), 'abcdefghjk');
  });

  test('other platforms and the default do nothing', () async {
    answer((_) => fail('no call expected'));
    final container = ProviderContainer();
    addTearDown(container.dispose);
    for (final other in [
      container.read(reminderAlarmsProvider),
      reminderAlarmsFor(TargetPlatform.iOS),
      reminderAlarmsFor(TargetPlatform.macOS),
    ]) {
      expect(other, isA<UnavailableReminderAlarms>());
      expect(await other.sync('user', [alarm]), isFalse);
      expect(await other.clear(), isTrue);
      expect(await other.permission(), ReminderPermission.denied);
      expect(await other.requestPermission(), isFalse);
      expect(await other.openSettings(), isFalse);
      expect(await other.takeOpened(), isNull);
      expect(await other.opened.isEmpty, isTrue);
    }
  });

  test('the manifest keeps the receivers private and asks no exact alarm', () {
    const path = 'android/app/src/main/AndroidManifest.xml';
    final local = File(path);
    final manifest = (local.existsSync() ? local : File('apps/mobile/$path'))
        .readAsStringSync();
    final receivers = RegExp(r'<receiver\b[^>]*>')
        .allMatches(manifest)
        .map((match) => match.group(0)!)
        .toList();
    expect(receivers, hasLength(2));
    for (final receiver in receivers) {
      expect(receiver, contains('android:exported="false"'));
    }
    expect(manifest, contains('android.permission.POST_NOTIFICATIONS'));
    expect(manifest, contains('android.permission.RECEIVE_BOOT_COMPLETED'));
    expect(manifest, isNot(contains('EXACT_ALARM')));
  });
}
