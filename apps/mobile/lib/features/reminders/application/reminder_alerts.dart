import 'package:flutter/foundation.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';

/// One alert this phone shows later.
@immutable
class ReminderAlert {
  const ReminderAlert({required this.id, required this.at, required this.text});

  final String id;
  final DateTime at;

  /// Never write it to a log (SEC-001).
  final String text;

  @override
  bool operator ==(Object other) =>
      other is ReminderAlert &&
      other.id == id &&
      other.at == at &&
      other.text == text;

  @override
  int get hashCode => Object.hash(id, at, text);
}

/// Whether this phone lets Relay show alerts.
enum ReminderPermission {
  granted,

  /// Nobody was asked yet.
  ask,

  /// The person said no.
  denied,

  /// Switched off in the settings of the phone.
  blocked,
}

/// The alarms of this phone. `app/` puts the platform's own service behind it.
abstract class ReminderAlerts {
  /// Makes [alerts] all there is for [account]: every open reminder, also those
  /// that are due already. An alarm that is late and an alert that is showing
  /// stay while their reminder is among them, and go when it is not.
  Future<void> sync(String account, List<ReminderAlert> alerts);

  /// Takes every alert away.
  Future<void> clear();

  Future<ReminderPermission> permission();

  /// Shows the question of the system.
  Future<ReminderPermission> requestPermission();

  /// Opens the page of the phone's settings that lets Relay alert.
  Future<void> openSettings();

  /// The reminder whose alert was tapped since the last call, or null.
  Future<String?> takeOpened();
}

final reminderAlertsProvider = Provider<ReminderAlerts>(
  (ref) => throw StateError('ReminderAlerts is provided by bootstrap'),
);

/// Read again after the question and when the person comes back from the
/// settings, by invalidating it.
final reminderPermissionProvider =
    FutureProvider.autoDispose<ReminderPermission>(
      (ref) => ref.watch(reminderAlertsProvider).permission(),
      retry: (count, error) => null,
    );

/// Whose reminders this phone has. The session is another feature (UIA-010),
/// so `app/` supplies it.
@immutable
sealed class ReminderAccount {
  const ReminderAccount();
}

/// The session is still being restored, or that failed for now: alerts that
/// are set stay.
final class ReminderAccountUnknown extends ReminderAccount {
  const ReminderAccountUnknown();
}

final class ReminderAccountNone extends ReminderAccount {
  const ReminderAccountNone();
}

final class ReminderAccountSignedIn extends ReminderAccount {
  const ReminderAccountSignedIn(this.id);

  final String id;

  @override
  bool operator ==(Object other) =>
      other is ReminderAccountSignedIn && other.id == id;

  @override
  int get hashCode => id.hashCode;
}

final reminderAccountProvider = Provider<ReminderAccount>(
  (ref) => throw StateError('reminderAccountProvider is set in app/'),
);
