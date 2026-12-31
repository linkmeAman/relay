import 'dart:async';

import 'package:fake_async/fake_async.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:relay/core/errors/relay_failure.dart';
import 'package:relay/features/reminders/application/reminder_alert_sync.dart';
import 'package:relay/features/reminders/application/reminder_alerts.dart';
import 'package:relay/features/reminders/data/reminders_repository.dart';

import '../../../support/reminder_fakes.dart';

final _account = NotifierProvider<_Account, ReminderAccount>(_Account.new);

class _Account extends Notifier<ReminderAccount> {
  @override
  ReminderAccount build() => const ReminderAccountUnknown();

  void become(ReminderAccount account) => state = account;
}

void main() {
  late FakeReminderAlerts alerts;
  late Map<String, FakeRemindersRepository> lists;

  setUp(() {
    alerts = FakeReminderAlerts();
    lists = {
      'a': FakeRemindersRepository([
        reminder('soon'),
        reminder('over', dueAt: reminderToday),
        reminder('done', doneAt: reminderToday),
      ]),
      'b': FakeRemindersRepository([reminder('other')]),
    };
  });

  /// Runs [body] with the sync listened to, as `app/` does.
  void run(
    void Function(FakeAsync async, void Function(ReminderAccount) become) body,
  ) => fakeAsync((async) {
    final container = ProviderContainer(
      overrides: [
        reminderAlertsProvider.overrideWithValue(alerts),
        reminderAccountProvider.overrideWith((ref) => ref.watch(_account)),
        remindersRepositoryProvider.overrideWith((ref) {
          final account = ref.watch(reminderAccountProvider);
          return account is ReminderAccountSignedIn
              ? lists[account.id]!
              : throw StateError('nobody is signed in');
        }),
      ],
    );
    container.listen(reminderAlertSyncProvider, (_, _) {});
    async.flushMicrotasks();
    body(async, (account) {
      container.read(_account.notifier).become(account);
      async.elapse(Duration.zero);
    });
    container.dispose();
    expect(async.pendingTimers, isEmpty);
  });

  const a = ReminderAccountSignedIn('a');
  const b = ReminderAccountSignedIn('b');

  test('sets every open reminder, also what is due, and follows', () {
    run((async, become) {
      expect(alerts.calls, isEmpty, reason: 'the session is not known yet');
      become(a);
      expect(alerts.calls, ['sync a over,soon']);
      lists['a']!.set([
        reminder('over', dueAt: reminderToday),
        reminder('new'),
      ]);
      async.elapse(Duration.zero);
      lists['a']!.set([]);
      async.elapse(Duration.zero);
      expect(alerts.calls, ['sync a over,soon', 'sync a over,new', 'sync a ']);
    });
  });

  test('the same list again sets nothing', () {
    run((async, become) {
      become(a);
      lists['a']!.set(lists['a']!.reminders);
      async.elapse(Duration.zero);
      expect(alerts.calls, ['sync a over,soon']);
    });
  });

  test('clears when nobody is signed in', () {
    run((async, become) {
      become(a);
      become(const ReminderAccountNone());
      expect(alerts.calls, ['sync a over,soon', 'clear']);
    });
  });

  test('a session that can\'t be restored for now keeps the alerts', () {
    run((async, become) {
      become(a);
      become(const ReminderAccountUnknown());
      expect(alerts.calls, ['sync a over,soon']);
    });
  });

  test('another account clears first and never gets the old list', () {
    run((async, become) {
      become(a);
      lists['b']!.silent = true;
      become(b);
      expect(alerts.calls, ['sync a over,soon', 'clear']);
    });
  });

  test('a list that can\'t be read leaves the alerts alone', () {
    lists['a']!.watchError = const RelayFailure(RelayErrorCode.storage);
    run((async, become) {
      become(a);
      expect(alerts.calls, isEmpty);
    });
  });

  test('one at a time, and only the newest of what waits', () {
    run((async, become) {
      final gate = alerts.gate = Completer<void>();
      become(a);
      lists['a']!.set([reminder('x')]);
      async.elapse(Duration.zero);
      become(const ReminderAccountNone());
      expect(alerts.calls, ['sync a over,soon']);
      alerts.gate = null;
      gate.complete();
      async.elapse(Duration.zero);
      expect(alerts.calls, ['sync a over,soon', 'clear']);
    });
  });

  test('what failed is tried twice more', () {
    alerts.failures = 1;
    run((async, become) {
      become(a);
      become(const ReminderAccountNone());
      alerts
        ..calls.clear()
        ..failures = 9;
      become(a);
      async.elapse(const Duration(minutes: 5));
      expect(alerts.calls, [
        'sync a over,soon',
        'sync a over,soon',
        'sync a over,soon',
      ]);
    });
  });

  test('a retry never brings back what is out of date', () {
    alerts.failures = 1;
    run((async, become) {
      become(a);
      become(const ReminderAccountNone());
      async.elapse(const Duration(minutes: 5));
      expect(alerts.calls, ['sync a over,soon', 'clear']);
    });
  });
}
