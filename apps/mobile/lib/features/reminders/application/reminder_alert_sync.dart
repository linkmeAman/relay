import 'dart:async';

import 'package:flutter/foundation.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';

import 'reminder_alerts.dart';
import 'reminders_providers.dart';

/// Gives this phone every open reminder, also what is due already, and takes all
/// alerts away when nobody is signed in. `app/` listens to it for as long as the
/// app runs, which also keeps the list of reminders open.
final reminderAlertSyncProvider = Provider<void>((ref) {
  final worker = _AlertWorker(ref.watch(reminderAlertsProvider));
  ref.onDispose(worker.dispose);
  // The account whose alerts may be set on this phone.
  String? owner;
  ref.listen(_wantedProvider, (_, wanted) {
    switch (wanted) {
      case _Keep():
        break;
      case _Clear():
        owner = null;
        worker.want((alerts) => alerts.clear());
      case _Wait(:final account):
        // Another person's texts must not show up while the list is read.
        if (owner != null && owner != account) {
          worker.want((alerts) => alerts.clear());
        }
        owner = account;
      case _Set(:final account, :final open):
        owner = account;
        worker.want((alerts) => alerts.sync(account, open));
    }
  }, fireImmediately: true);
});

@immutable
sealed class _Wanted {
  const _Wanted();
}

final class _Keep extends _Wanted {
  const _Keep();
}

final class _Clear extends _Wanted {
  const _Clear();
}

final class _Wait extends _Wanted {
  const _Wait(this.account);

  final String account;

  @override
  bool operator ==(Object other) => other is _Wait && other.account == account;

  @override
  int get hashCode => account.hashCode;
}

final class _Set extends _Wanted {
  const _Set(this.account, this.open);

  final String account;
  final List<ReminderAlert> open;

  @override
  bool operator ==(Object other) =>
      other is _Set && other.account == account && listEquals(other.open, open);

  @override
  int get hashCode => Object.hash(account, Object.hashAll(open));
}

/// Account and list from one reading, so that the list of the last account is
/// never set for the next one.
final _wantedProvider = Provider.autoDispose<_Wanted>((ref) {
  switch (ref.watch(reminderAccountProvider)) {
    case ReminderAccountUnknown():
      return const _Keep();
    case ReminderAccountNone():
      return const _Clear();
    case ReminderAccountSignedIn(:final id):
      final list = ref.watch(remindersProvider);
      // While it is read again it still holds the old one.
      if (list.isLoading || list.hasError) return _Wait(id);
      return _Set(id, [
        for (final each in list.requireValue)
          if (!each.isDone)
            ReminderAlert(id: each.id, at: each.dueAt, text: each.text),
      ]);
  }
});

/// Does one thing at a time and always the newest: a late answer can't bring
/// old alerts back. What failed is tried twice more.
class _AlertWorker {
  _AlertWorker(this._alerts);

  static const int _tries = 3;
  static const Duration _pause = Duration(seconds: 5);

  final ReminderAlerts _alerts;
  Future<void> Function(ReminderAlerts alerts)? _job;
  Timer? _retry;
  int _failed = 0;
  bool _busy = false;
  bool _disposed = false;

  void want(Future<void> Function(ReminderAlerts alerts) job) {
    _job = job;
    _failed = 0;
    _retry?.cancel();
    if (!_busy) unawaited(_work());
  }

  Future<void> _work() async {
    _busy = true;
    while (_job != null && !_disposed) {
      final job = _job!;
      try {
        await job(_alerts);
        if (identical(_job, job)) _job = null;
      } on Object {
        // Something newer came in between: do that instead.
        if (!identical(_job, job)) continue;
        _failed += 1;
        if (_failed < _tries && !_disposed) {
          _retry = Timer(_pause * _failed, () {
            if (!_busy) unawaited(_work());
          });
        } else {
          _job = null;
        }
        break;
      }
    }
    _busy = false;
  }

  void dispose() {
    _disposed = true;
    _retry?.cancel();
  }
}
