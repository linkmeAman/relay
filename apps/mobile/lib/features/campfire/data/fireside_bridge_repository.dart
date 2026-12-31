import 'dart:async';

import '../../../bridge/generated/api.dart' as bridge_api;
import '../../../bridge/generated/api/together.dart' as bridge;
import '../../../core/errors/bridge_error_mapper.dart';
import '../../../services/engine/account_engine.dart';
import '../domain/fireside_models.dart';
import 'fireside_bridge_api.dart';
import 'fireside_repository.dart';

BridgeErrorFields? _unwrapBridgeError(Object error) {
  if (error is bridge_api.BridgeError) {
    return (code: error.code, message: error.message);
  }
  return null;
}

/// Bridge-backed [FiresideRepository] (UIA-015, UIA-018).
///
/// Answers lie in the chat's encrypted store, so answer calls go through the
/// account's [AccountEngine], which configures the engine, maps errors and
/// drops what arrives after the account has ended.
class FiresideBridgeRepository implements FiresideRepository {
  FiresideBridgeRepository(
    this._engine, {
    this._api = const FrbFiresideBridgeApi(),
  });

  final AccountEngine _engine;
  final FiresideBridgeApi _api;
  final StreamController<(String, String)> _changed =
      StreamController.broadcast();

  Future<void> dispose() => _changed.close();

  @override
  FiresideQuestion question(String day) {
    final row = guardBridgeSync(
      () => _api.question(day),
      unwrapBridgeError: _unwrapBridgeError,
    );
    return FiresideQuestion(first: row.first, second: row.second);
  }

  @override
  Future<FiresideAnswerResult> answer(
    String conversationId,
    String day,
    FiresidePick choice,
  ) async {
    final result = await _engine.runForAccount(
      () => _api.answer(
        conversationId: conversationId,
        day: day,
        choice: _bridgeChoice(choice),
      ),
    );
    final mapped = switch (result) {
      bridge.FiresideResult.sent => FiresideAnswerResult.sent,
      bridge.FiresideResult.alreadyAnswered =>
        FiresideAnswerResult.alreadyAnswered,
      bridge.FiresideResult.cannotShare => FiresideAnswerResult.cannotShare,
    };
    if (mapped != FiresideAnswerResult.cannotShare && !_changed.isClosed) {
      _changed.add((conversationId, day));
    }
    return mapped;
  }

  @override
  Future<FiresideAnswers> answers(String conversationId, String day) async {
    final row = await _engine.runForAccount(
      () => _api.answers(conversationId: conversationId, day: day),
    );
    return FiresideAnswers(mine: _pick(row.mine), theirs: _pick(row.theirs));
  }

  @override
  Stream<FiresideAnswers> watchAnswers(String conversationId, String day) {
    late final StreamController<FiresideAnswers> out;
    StreamSubscription<Object?>? chats;
    StreamSubscription<(String, String)>? own;
    var dirty = true;
    var busy = false;
    FiresideAnswers? last;

    Future<void> work() async {
      if (busy) return;
      busy = true;
      try {
        while (!out.isClosed && dirty) {
          dirty = false;
          try {
            final current = await answers(conversationId, day);
            if (!out.isClosed && current != last) {
              last = current;
              out.add(current);
            }
          } on Object catch (error, stackTrace) {
            // Only a change during the failed read asks for another one now.
            final changed = dirty;
            dirty = true;
            last = null;
            if (!out.isClosed) out.addError(error, stackTrace);
            if (!changed) break;
          }
        }
      } finally {
        busy = false;
      }
    }

    out = StreamController<FiresideAnswers>(
      onListen: () {
        own = _changed.stream.listen((event) {
          if (event.$1 != conversationId || event.$2 != day) return;
          dirty = true;
          unawaited(work());
        });
        chats = _engine.watchForAccount(_api.changes).listen((event) {
          final relevant = switch (event.kind) {
            'resync_all' => true,
            'messages' || 'pending' =>
              event.conversationId == null ||
                  event.conversationId == conversationId,
            _ => false,
          };
          if (!relevant) return;
          dirty = true;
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
  String dayId(DateTime day) {
    String digits(int number, int width) => '$number'.padLeft(width, '0');
    final local = day.toLocal();
    return '${digits(local.year, 4)}-${digits(local.month, 2)}-'
        '${digits(local.day, 2)}';
  }

  static bridge.FiresideChoice _bridgeChoice(FiresidePick choice) =>
      switch (choice) {
        FiresidePick.first => bridge.FiresideChoice.first,
        FiresidePick.second => bridge.FiresideChoice.second,
      };

  static FiresidePick? _pick(bridge.FiresideChoice? choice) => switch (choice) {
    bridge.FiresideChoice.first => FiresidePick.first,
    bridge.FiresideChoice.second => FiresidePick.second,
    null => null,
  };
}
