import 'dart:async';

import '../../../bridge/generated/api/together.dart' as bridge;
import '../../../services/engine/account_engine.dart';
import '../domain/reminder_models.dart';
import 'reminders_bridge_api.dart';
import 'reminders_repository.dart';

/// Bridge-backed [RemindersRepository] (UIA-015, UIA-018, ADR-077).
///
/// Reminders lie in the chat's encrypted store, so every call goes through the
/// account's [AccountEngine], which configures the engine, maps errors and
/// drops what arrives after the account has ended.
class BridgeRemindersRepository implements RemindersRepository {
  BridgeRemindersRepository(
    this._engine, {
    this._api = const FrbRemindersBridgeApi(),
  });

  final AccountEngine _engine;
  final RemindersBridgeApi _api;

  /// A change made here, for every open list.
  final StreamController<void> _changed = StreamController.broadcast();

  Future<void> dispose() => _changed.close();

  @override
  Stream<List<Reminder>> watch() {
    late final StreamController<List<Reminder>> out;
    StreamSubscription<Object?>? chats;
    StreamSubscription<void>? own;
    // What to look at in the next round.
    final dirty = <String?>{null};
    var reload = true;
    var busy = false;

    Future<void> work() async {
      if (busy) return;
      busy = true;
      try {
        while (!out.isClosed && (reload || dirty.isNotEmpty)) {
          var changed = reload;
          final look = dirty.contains(null) ? [null] : dirty.toList();
          reload = false;
          dirty.clear();
          try {
            for (final chat in look) {
              final done = await _engine.runForAccount(
                () => _api.refresh(chat),
              );
              changed = done || changed;
            }
            if (!changed) continue;
            final list = await _engine.runForAccount(_api.list);
            if (!out.isClosed) out.add([for (final row in list) _map(row)]);
          } on Object catch (error, stackTrace) {
            // Only a change during the failed read asks for another one now.
            final again = reload || dirty.isNotEmpty;
            // The next change reads everything again.
            reload = true;
            if (!out.isClosed) out.addError(error, stackTrace);
            if (!again) break;
          }
        }
      } finally {
        busy = false;
      }
    }

    out = StreamController<List<Reminder>>(
      onListen: () {
        own = _changed.stream.listen((_) {
          reload = true;
          unawaited(work());
        });
        chats = _engine.watchForAccount(_api.changes).listen((event) {
          switch (event.kind) {
            case 'messages':
              dirty.add(event.conversationId);
            case 'resync_all':
              dirty.add(null);
              reload = true;
            default:
              return;
          }
          unawaited(work());
        }, onDone: () => unawaited(out.close()));
        unawaited(work());
      },
      onCancel: () async {
        await own?.cancel();
        await chats?.cancel();
      },
    );
    return out.stream;
  }

  @override
  Future<Reminder> add({
    required String text,
    required DateTime dueAt,
    String? conversationId,
    required bool shared,
  }) async {
    final added = await _engine.runForAccount(
      () => _api.add(
        text: text,
        dueAt: _seconds(dueAt),
        offsetMinutes: _offset(dueAt),
        conversationId: conversationId,
        shared: shared,
      ),
    );
    _check(added.result);
    final id = added.id;
    if (id == null) throw const ReminderFailure(ReminderProblem.other);
    _tell();
    return Reminder(
      id: id,
      text: text,
      dueAt: dueAt,
      conversationId: conversationId,
      shared: shared,
    );
  }

  @override
  Future<void> accept(ReminderOffer offer) async {
    _check(
      await _engine.runForAccount(
        () => _api.accept(
          id: offer.id,
          text: offer.text,
          dueAt: _seconds(offer.dueAt),
          offsetMinutes: _offset(offer.dueAt),
          conversationId: offer.conversationId,
        ),
      ),
    );
    _tell();
  }

  @override
  Future<void> move(String id, DateTime dueAt) async {
    _check(
      await _engine.runForAccount(
        () => _api.move(
          id: id,
          dueAt: _seconds(dueAt),
          offsetMinutes: _offset(dueAt),
        ),
      ),
    );
    _tell();
  }

  @override
  Future<void> done(String id) async {
    await _engine.runForAccount(() => _api.done(id));
    _tell();
  }

  @override
  Future<void> delete(String id) async {
    await _engine.runForAccount(() => _api.delete(id));
    _tell();
  }

  void _tell() {
    if (!_changed.isClosed) _changed.add(null);
  }

  static int _seconds(DateTime time) => time.millisecondsSinceEpoch ~/ 1000;

  static int _offset(DateTime time) => time.toLocal().timeZoneOffset.inMinutes;

  static void _check(bridge.ReminderResult result) {
    final problem = switch (result) {
      bridge.ReminderResult.stored => null,
      bridge.ReminderResult.full => ReminderProblem.full,
      bridge.ReminderResult.timePast => ReminderProblem.timePast,
      // An empty text never gets here.
      bridge.ReminderResult.text => ReminderProblem.textTooLong,
      bridge.ReminderResult.cannotShare => ReminderProblem.cannotShare,
      bridge.ReminderResult.gone => ReminderProblem.other,
    };
    if (problem != null) throw ReminderFailure(problem);
  }

  static DateTime _time(int seconds) =>
      DateTime.fromMillisecondsSinceEpoch(seconds * 1000);

  static Reminder _map(bridge.ReminderEntry row) => Reminder(
    id: row.id,
    text: row.text,
    dueAt: _time(row.dueAt.toInt()),
    conversationId: row.conversationId,
    peerHandle: row.peerHandle,
    shared: row.shared,
    doneAt: switch (row.doneAt) {
      final at? => _time(at.toInt()),
      null => null,
    },
  );
}
