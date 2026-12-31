import 'dart:async';

import 'package:flutter_riverpod/misc.dart';
import 'package:relay/features/reminders/application/reminder_alerts.dart';
import 'package:relay/features/reminders/application/reminders_providers.dart';
import 'package:relay/features/reminders/data/reminders_repository.dart';
import 'package:relay/features/reminders/domain/reminder_models.dart';

/// A Thursday afternoon.
final DateTime reminderToday = DateTime(2026, 12, 31, 15);

Reminder reminder(
  String id, {
  String? text,
  DateTime? dueAt,
  String? peer,
  bool? shared,
  DateTime? doneAt,
}) => Reminder(
  id: id,
  text: text ?? 'Reminder $id',
  dueAt: dueAt ?? DateTime(2026, 12, 31, 18),
  conversationId: peer == null ? null : 'c-$peer',
  peerHandle: peer,
  shared: shared ?? peer != null,
  doneAt: doneAt,
);

/// Reminders in memory. It behaves like the engine: every change is seen by
/// [watch], accepting twice is harmless, and the first Done counts.
class FakeRemindersRepository implements RemindersRepository {
  FakeRemindersRepository([List<Reminder> reminders = const []])
    : _reminders = [...reminders];

  final StreamController<void> _changes = StreamController.broadcast(
    sync: true,
  );
  List<Reminder> _reminders;
  int _nextId = 1;

  List<Reminder> get reminders => List.unmodifiable(_reminders);

  /// What was called, such as `done a`.
  final List<String> calls = [];

  /// Thrown by the next change.
  Object? fail;

  /// Holds changes back while it is set.
  Completer<void>? gate;

  /// Thrown by [watch].
  Object? watchError;

  /// Never answers [watch].
  bool silent = false;

  void set(List<Reminder> reminders) {
    _reminders = [...reminders];
    _changes.add(null);
  }

  List<Reminder> get _sorted =>
      [..._reminders]..sort((a, b) => a.dueAt.compareTo(b.dueAt));

  @override
  Stream<List<Reminder>> watch() => Stream.multi((listener) {
    if (watchError case final error?) {
      listener.addError(error);
      return;
    }
    if (silent) return;
    listener.add(_sorted);
    final changes = _changes.stream.listen((_) => listener.add(_sorted));
    listener.onCancel = changes.cancel;
  });

  Future<void> _change(String call) async {
    calls.add(call);
    await gate?.future;
    final error = fail;
    fail = null;
    if (error != null) throw error;
  }

  @override
  Future<Reminder> add({
    required String text,
    required DateTime dueAt,
    String? conversationId,
    required bool shared,
  }) async {
    await _change('add');
    final added = Reminder(
      id: 'new-${_nextId++}',
      text: text,
      dueAt: dueAt,
      conversationId: conversationId,
      peerHandle: conversationId?.replaceFirst('c-', ''),
      shared: shared,
    );
    set([..._reminders, added]);
    return added;
  }

  @override
  Future<void> accept(ReminderOffer offer) async {
    await _change('accept ${offer.id}');
    if (_reminders.any((each) => each.id == offer.id)) return;
    set([
      ..._reminders,
      Reminder(
        id: offer.id,
        text: offer.text,
        dueAt: offer.dueAt,
        conversationId: offer.conversationId,
        peerHandle: offer.conversationId.replaceFirst('c-', ''),
        shared: true,
      ),
    ]);
  }

  @override
  Future<void> move(String id, DateTime dueAt) async {
    await _change('move $id');
    _replace(id, (each) => _copy(each, dueAt: dueAt));
  }

  @override
  Future<void> done(String id) async {
    await _change('done $id');
    _replace(id, (each) => _copy(each, doneAt: each.doneAt ?? reminderToday));
  }

  @override
  Future<void> delete(String id) async {
    await _change('delete $id');
    set([
      for (final each in _reminders)
        if (each.id != id) each,
    ]);
  }

  void _replace(String id, Reminder Function(Reminder) change) =>
      set([for (final each in _reminders) each.id == id ? change(each) : each]);

  static Reminder _copy(Reminder from, {DateTime? dueAt, DateTime? doneAt}) =>
      Reminder(
        id: from.id,
        text: from.text,
        dueAt: dueAt ?? from.dueAt,
        conversationId: from.conversationId,
        peerHandle: from.peerHandle,
        shared: from.shared,
        doneAt: doneAt ?? from.doneAt,
      );
}

class FakeReminderAlerts implements ReminderAlerts {
  FakeReminderAlerts({
    this.current = ReminderPermission.granted,
    this.answer = ReminderPermission.granted,
  });

  ReminderPermission current;

  /// What the person says to the question of the system.
  ReminderPermission answer;

  /// `sync <account> <ids>` and `clear`, in order.
  final List<String> calls = [];
  int asked = 0;
  int settingsOpened = 0;

  /// How many of the next calls of [sync] and [clear] fail.
  int failures = 0;

  /// Holds [permission] back while it is set.
  Completer<void>? permissionGate;

  /// Holds [sync] and [clear] back while it is set.
  Completer<void>? gate;

  Future<void> _call(String call) async {
    calls.add(call);
    await gate?.future;
    if (failures > 0) {
      failures -= 1;
      throw StateError('alarm service');
    }
  }

  @override
  Future<void> sync(String account, List<ReminderAlert> alerts) =>
      _call('sync $account ${[for (final each in alerts) each.id].join(',')}');

  @override
  Future<void> clear() => _call('clear');

  @override
  Future<ReminderPermission> permission() async {
    await permissionGate?.future;
    return current;
  }

  @override
  Future<ReminderPermission> requestPermission() async {
    asked += 1;
    return current = answer;
  }

  @override
  Future<void> openSettings() async => settingsOpened += 1;

  @override
  Future<String?> takeOpened() async => null;
}

List<Override> reminderOverrides(
  FakeRemindersRepository repository, {
  FakeReminderAlerts? alerts,
  DateTime Function()? clock,
  ReminderAccount Function()? account,
}) => [
  remindersRepositoryProvider.overrideWithValue(repository),
  reminderAlertsProvider.overrideWithValue(alerts ?? FakeReminderAlerts()),
  reminderClockProvider.overrideWithValue(clock ?? () => reminderToday),
  reminderAccountProvider.overrideWith(
    (ref) => account?.call() ?? const ReminderAccountSignedIn('me'),
  ),
];
