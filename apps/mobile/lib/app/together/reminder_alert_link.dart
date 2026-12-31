import 'dart:async';

import 'package:flutter_riverpod/flutter_riverpod.dart';

import '../../features/auth/application/session_controller.dart';
import '../../features/auth/application/session_state.dart';
import '../../features/reminders/application/reminder_alert_sync.dart';
import '../../features/reminders/application/reminder_alerts.dart';
import '../../features/reminders/presentation/reminders_routes.dart';
import '../../services/reminders/reminder_alarms.dart' as phone;
import '../router/app_router.dart';
import '../router/routes.dart';

/// Whether this phone has reminders. Off unless the start of the app turns it
/// on, so that nothing of it runs elsewhere.
final remindersOnProvider = Provider<bool>((ref) => false);

/// The account whose alerts may be set, from the session.
final sessionReminderAccountProvider = Provider<ReminderAccount>((ref) {
  final (status, server, user) = ref.watch(
    sessionControllerProvider.select(
      (session) => (
        session.status,
        session.identity?.serverUrl,
        session.identity?.userId,
      ),
    ),
  );
  return switch (status) {
    SessionStatus.unknown ||
    SessionStatus.restoreFailed => const ReminderAccountUnknown(),
    SessionStatus.signedOut => const ReminderAccountNone(),
    SessionStatus.signedIn => ReminderAccountSignedIn('$server $user'),
  };
});

/// Keeps the alarms of the phone right and opens the list when an alert was
/// tapped. The app listens to it for as long as it runs.
final reminderAlertLinkProvider = Provider<void>((ref) {
  if (!ref.watch(remindersOnProvider)) return;
  ref.listen(reminderAlertSyncProvider, (_, _) {});
  final alarms = ref.watch(phone.reminderAlarmsProvider);

  void open(String id) => unawaited(
    ref
        .read(appRouterProvider)
        .pushNamed(
          AppRoutes.remindersName,
          queryParameters: {RemindersRoutes.openParam: id},
        ),
  );

  // A tap that started the app waits until somebody is signed in.
  StreamSubscription<String>? taps;
  ref.listen(
    sessionControllerProvider.select(
      (session) => session.status == SessionStatus.signedIn,
    ),
    (_, signedIn) async {
      if (!signedIn) {
        unawaited(taps?.cancel());
        taps = null;
        return;
      }
      taps ??= alarms.opened.listen(open);
      final id = await alarms.takeOpened();
      if (id != null && ref.mounted) open(id);
    },
    fireImmediately: true,
  );
  ref.onDispose(() => taps?.cancel());
});
