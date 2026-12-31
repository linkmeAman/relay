import '../../features/reminders/application/reminder_alerts.dart';
import '../../services/reminders/reminder_alarms.dart' as phone;

/// The alarms of this phone, as the reminders use them.
class PhoneReminderAlerts implements ReminderAlerts {
  const PhoneReminderAlerts(this._alarms);

  final phone.ReminderAlarms _alarms;

  /// The caller tries a failure again.
  static void _check(bool worked) {
    if (!worked) throw StateError('The alarms were not changed');
  }

  @override
  Future<void> sync(String account, List<ReminderAlert> alerts) async => _check(
    await _alarms.sync(account, [
      for (final alert in alerts)
        phone.ReminderAlarm(id: alert.id, at: alert.at, text: alert.text),
    ]),
  );

  @override
  Future<void> clear() async => _check(await _alarms.clear());

  @override
  Future<ReminderPermission> permission() async =>
      switch (await _alarms.permission()) {
        phone.ReminderPermission.granted => ReminderPermission.granted,
        phone.ReminderPermission.denied => ReminderPermission.denied,
        phone.ReminderPermission.ask => ReminderPermission.ask,
        phone.ReminderPermission.blocked => ReminderPermission.blocked,
      };

  @override
  Future<ReminderPermission> requestPermission() async {
    if (await _alarms.requestPermission()) return ReminderPermission.granted;
    return permission();
  }

  @override
  Future<void> openSettings() => _alarms.openSettings();

  @override
  Future<String?> takeOpened() => _alarms.takeOpened();
}
