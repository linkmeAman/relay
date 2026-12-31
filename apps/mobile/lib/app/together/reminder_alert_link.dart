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

  void open(String id) {
    final router = ref.read(appRouterProvider);
    final query = {RemindersRoutes.openParam: id};
    unawaited(
      router.state.uri.path == AppRoutes.reminders
          ? router.pushReplacementNamed(
              AppRoutes.remindersName,
              queryParameters: query,
            )
          : router.pushNamed(AppRoutes.remindersName, queryParameters: query),
    );
  }

  // A tap that started the app waits until somebody is signed in.
  StreamSubscription<String>? taps;
  var generation = 0;
  var signedOutSinceSignIn = false;
  ref.listen(
    sessionControllerProvider.select(
      (session) => (
        session.status,
        session.identity?.serverUrl,
        session.identity?.userId,
      ),
    ),
    (_, account) async {
      final current = ++generation;
      final (status, server, user) = account;
      if (status != SessionStatus.signedIn || user == null) {
        unawaited(taps?.cancel());
        taps = null;
        if (status == SessionStatus.signedOut) {
          signedOutSinceSignIn = true;
          try {
            await alarms.takeOpened();
          } on Object catch (_) {}
        }
        return;
      }
      unawaited(taps?.cancel());
      final discard = signedOutSinceSignIn;
      signedOutSinceSignIn = false;
      final waiting = alarms.takeOpened();
      taps = alarms.opened.listen((id) {
        if (ref.mounted && current == generation) open(id);
      });
      if (discard) {
        try {
          await waiting;
        } on Object catch (_) {}
        return;
      }
      final id = await waiting;
      if (id != null && ref.mounted && current == generation) {
        final session = ref.read(sessionControllerProvider);
        if (session.status == SessionStatus.signedIn &&
            session.identity?.serverUrl == server &&
            session.identity?.userId == user) {
          open(id);
        }
      }
    },
    fireImmediately: true,
  );
  ref.onDispose(() => taps?.cancel());
});
