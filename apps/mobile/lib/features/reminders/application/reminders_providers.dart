import 'dart:async';

import 'package:flutter_riverpod/flutter_riverpod.dart';

import '../../../core/errors/relay_failure.dart';
import '../data/reminders_repository.dart';
import '../domain/reminder_models.dart';

/// The time, replaceable in tests.
final reminderClockProvider = Provider<DateTime Function()>(
  (ref) => DateTime.now,
);

/// The person's reminders. A storage failure shows at once: Riverpod's retries
/// would hide it behind the loading state (UID-017).
final remindersProvider = StreamProvider.autoDispose<List<Reminder>>(
  (ref) => ref.watch(remindersRepositoryProvider).watch(),
  retry: (count, error) =>
      error is RelayFailure && error.code == RelayErrorCode.storage
      ? null
      : ProviderContainer.defaultRetry(count, error),
);

/// Now, again at the start of every minute: a reminder becomes due and
/// "Tomorrow" becomes "Today" while a page is open.
final reminderNowProvider = NotifierProvider.autoDispose<ReminderNow, DateTime>(
  ReminderNow.new,
);

class ReminderNow extends Notifier<DateTime> {
  @override
  DateTime build() {
    final clock = ref.watch(reminderClockProvider);
    Timer? timer;
    void wait() {
      timer = Timer(Duration(seconds: 60 - clock().second), () {
        state = clock();
        wait();
      });
    }

    wait();
    ref.onDispose(() => timer?.cancel());
    return clock();
  }
}

/// The offers of one chat that the person said no to. Only this phone knows,
/// and only for this visit: it ends when nothing of the chat watches it any
/// more. The chat page watches it, so that scrolling a card away does not
/// bring its buttons back.
final refusedRemindersProvider = NotifierProvider.autoDispose
    .family<RefusedReminders, Set<String>, String>(
      (conversationId) => RefusedReminders(),
    );

class RefusedReminders extends Notifier<Set<String>> {
  @override
  Set<String> build() => const {};

  void refuse(String id) => state = {...state, id};
}
