import 'dart:async';

import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';

/// Whether Android may show the alerts.
enum ReminderPermission {
  /// Alerts are shown.
  granted,

  /// Refused once; asking again is possible.
  denied,

  /// The user was not asked yet.
  ask,

  /// Only the settings of the phone can turn alerts on.
  blocked,
}

/// One reminder that should alert.
@immutable
class ReminderAlarm {
  const ReminderAlarm({required this.id, required this.at, required this.text});

  /// The reminder's ID.
  final String id;

  /// When it is due; the alert can come some minutes later.
  final DateTime at;

  /// The title of the alert. Private: never log it (SEC-001).
  final String text;
}

/// Sets the phone's alarms for reminders.
abstract interface class ReminderAlarms {
  /// Replaces all alarms with those of [alarms], the account's open reminders.
  ///
  /// Those already due get no new alarm, but keep one that Android has not
  /// fired yet, and their alert stays on the screen. All other alerts go.
  /// False means it failed.
  Future<bool> sync(String account, List<ReminderAlarm> alarms);

  /// Removes all alarms and alerts, for sign-out. False means it failed.
  Future<bool> clear();

  /// Reads whether alerts are shown.
  Future<ReminderPermission> permission();

  /// Asks the user, where Android allows it; true means alerts are shown.
  Future<bool> requestPermission();

  /// Opens the phone's settings for alerts; false means it was not possible.
  Future<bool> openSettings();

  /// The ID of the reminder whose alert was tapped, once; null without a tap.
  ///
  /// Call it when the app starts. While something listens to [opened], later
  /// taps arrive there instead.
  Future<String?> takeOpened();

  /// The IDs of reminders whose alerts are tapped while the app runs.
  Stream<String> get opened;
}

/// The alarms of platforms without them.
class UnavailableReminderAlarms implements ReminderAlarms {
  const UnavailableReminderAlarms();
  @override
  Future<bool> sync(String account, List<ReminderAlarm> alarms) async => false;
  @override
  Future<bool> clear() async => true;
  @override
  Future<ReminderPermission> permission() async => ReminderPermission.denied;
  @override
  Future<bool> requestPermission() async => false;
  @override
  Future<bool> openSettings() async => false;
  @override
  Future<String?> takeOpened() async => null;
  @override
  Stream<String> get opened => const Stream.empty();
}

/// The Android method channel adapter; errors return safe defaults.
class MethodChannelReminderAlarms implements ReminderAlarms {
  MethodChannelReminderAlarms({
    this.channel = const MethodChannel('relay/reminders'),
  });
  final MethodChannel channel;

  // Android only says that a tap waits, and it is taken from there. So it is
  // handed out once, and stays for [takeOpened] while nobody listens.
  late final StreamController<String> _opened = StreamController.broadcast(
    onListen: () => channel.setMethodCallHandler((call) async {
      if (call.method != 'opened') throw MissingPluginException();
      final id = await takeOpened();
      if (id != null) _opened.add(id);
    }),
    onCancel: () => channel.setMethodCallHandler(null),
  );

  Future<Object?> _call(String method, [Object? arguments]) async {
    try {
      return await channel.invokeMethod<Object?>(method, arguments);
    } on PlatformException {
      return null;
    } on MissingPluginException {
      return null;
    }
  }

  @override
  Future<bool> sync(String account, List<ReminderAlarm> alarms) async =>
      await _call('sync', {
        'account': account,
        'items': [
          for (final alarm in alarms)
            {
              'id': alarm.id,
              'at': alarm.at.millisecondsSinceEpoch,
              'text': alarm.text,
            },
        ],
      }) ==
      true;

  @override
  Future<bool> clear() async => await _call('clear') == true;

  @override
  Future<ReminderPermission> permission() async =>
      ReminderPermission.values.asNameMap()[await _call('permission')] ??
      ReminderPermission.denied;

  @override
  Future<bool> requestPermission() async =>
      await _call('requestPermission') == ReminderPermission.granted.name;

  @override
  Future<bool> openSettings() async => await _call('openSettings') == true;

  @override
  Future<String?> takeOpened() async {
    final id = await _call('takeOpened');
    return id is String ? id : null;
  }

  @override
  Stream<String> get opened => _opened.stream;
}

/// The alarms for this platform: only Android has them.
ReminderAlarms reminderAlarmsFor(TargetPlatform platform) =>
    platform == TargetPlatform.android
    ? MethodChannelReminderAlarms()
    : const UnavailableReminderAlarms();

/// The alarms used by the app.
final reminderAlarmsProvider = Provider<ReminderAlarms>(
  (ref) => const UnavailableReminderAlarms(),
);
