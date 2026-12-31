import 'dart:async';

import 'package:flutter_test/flutter_test.dart';
import 'package:relay/bridge/generated/api/chat.dart' as bridge_chat;
import 'package:relay/bridge/generated/api/together.dart' as bridge;
import 'package:relay/core/errors/relay_failure.dart';
import 'package:relay/features/reminders/data/bridge_reminders_repository.dart';
import 'package:relay/features/reminders/data/reminders_bridge_api.dart';
import 'package:relay/features/reminders/domain/reminder_models.dart';

import '../../../support/fake_account_engine.dart';

const _id = '23456789ab';

class _Api implements RemindersBridgeApi {
  final List<String> calls = [];
  final events = StreamController<bridge_chat.ChatChangeEvent>.broadcast();
  bridge.ReminderResult result = bridge.ReminderResult.stored;
  bool refreshed = false;
  Object? listError;
  Completer<void>? listGate;
  List<bridge.ReminderEntry> rows = const [
    bridge.ReminderEntry(
      id: _id,
      text: 'Buy milk',
      dueAt: 1798720200,
      conversationId: 'c-1',
      peerHandle: 'bob',
      shared: true,
    ),
  ];

  @override
  Future<List<bridge.ReminderEntry>> list() async {
    calls.add('list');
    await listGate?.future;
    if (listError case final error?) throw error;
    return rows;
  }

  @override
  Future<bridge.ReminderAddResult> add({
    required String text,
    required int dueAt,
    required int offsetMinutes,
    required String? conversationId,
    required bool shared,
  }) async {
    calls.add('add $text $dueAt $conversationId $shared');
    final stored = result == bridge.ReminderResult.stored;
    return bridge.ReminderAddResult(result: result, id: stored ? _id : null);
  }

  @override
  Future<bridge.ReminderResult> accept({
    required String id,
    required String text,
    required int dueAt,
    required int offsetMinutes,
    required String conversationId,
  }) async {
    calls.add('accept $id $text $dueAt $conversationId');
    return result;
  }

  @override
  Future<bridge.ReminderResult> move({
    required String id,
    required int dueAt,
    required int offsetMinutes,
  }) async {
    calls.add('move $id $dueAt');
    return result;
  }

  @override
  Future<void> done(String id) async => calls.add('done $id');

  @override
  Future<void> delete(String id) async => calls.add('delete $id');

  @override
  Future<bool> refresh(String? conversationId) async {
    calls.add('refresh $conversationId');
    return refreshed;
  }

  @override
  Stream<bridge_chat.ChatChangeEvent> changes() => events.stream;

  void event(String kind, [String? conversationId]) => events.add(
    bridge_chat.ChatChangeEvent(kind: kind, conversationId: conversationId),
  );
}

void main() {
  late _Api api;
  late BridgeRemindersRepository repository;
  final due = DateTime.utc(2026, 12, 31, 12, 30);

  setUp(() {
    api = _Api();
    repository = BridgeRemindersRepository(FakeAccountEngine(), api: api);
  });

  test('the list follows changes made here and done messages', () async {
    final lists = <List<Reminder>>[];
    final watching = repository.watch().listen(lists.add);
    await pumpEventQueue();
    expect(lists.single.single.dueAt.toUtc(), due);
    expect(lists.single.single.peerHandle, 'bob');
    expect(api.calls, ['refresh null', 'list']);

    // A message that finishes nothing causes no new list.
    api.calls.clear();
    api
      ..event('messages', 'c-1')
      ..event('conversations')
      ..event('pending', 'c-1');
    await pumpEventQueue();
    expect(api.calls, ['refresh c-1']);
    expect(lists, hasLength(1));

    api.refreshed = true;
    api.event('messages', 'c-1');
    await pumpEventQueue();
    expect(lists, hasLength(2));
    api.refreshed = false;

    await repository.done(_id);
    await pumpEventQueue();
    expect(lists, hasLength(3));
    api.event('resync_all');
    await pumpEventQueue();
    expect(lists, hasLength(4));

    await watching.cancel();
    await repository.delete(_id);
    await pumpEventQueue();
    expect(lists, hasLength(4));
  });

  test('changes during a reading are read once more, not lost', () async {
    final lists = <List<Reminder>>[];
    final gate = api.listGate = Completer<void>();
    final watching = repository.watch().listen(lists.add);
    await pumpEventQueue();
    await repository.done(_id);
    await repository.move(_id, due);
    api.listGate = null;
    gate.complete();
    await pumpEventQueue();
    expect(api.calls.where((call) => call == 'list'), hasLength(2));
    expect(lists, hasLength(2));
    await watching.cancel();
  });

  test('a failed reading is told and the next change reads again', () async {
    final events = <Object>[];
    api.listError = const RelayFailure(RelayErrorCode.storage);
    final watching = repository.watch().listen(
      events.add,
      onError: (Object error) => events.add(error),
    );
    await pumpEventQueue();
    expect(events.single, isA<RelayFailure>());
    api.listError = null;
    api.event('messages', 'c-9');
    await pumpEventQueue();
    expect(events.last, isA<List<Reminder>>());
    await watching.cancel();
  });

  test('a change during a failing reading is read again', () async {
    final events = <Object>[];
    final gate = api.listGate = Completer<void>();
    api.listError = const RelayFailure(RelayErrorCode.storage);
    final watching = repository.watch().listen(
      events.add,
      onError: (Object error) {
        events.add(error);
        api.listError = null;
      },
    );
    await pumpEventQueue();
    await repository.done(_id);
    api.listGate = null;
    gate.complete();
    await pumpEventQueue();
    expect(events, [isA<RelayFailure>(), isA<List<Reminder>>()]);
    await watching.cancel();
  });

  test('readings that keep failing stop until the next change', () async {
    final events = <Object>[];
    final gate = api.listGate = Completer<void>();
    api.listError = const RelayFailure(RelayErrorCode.storage);
    final watching = repository.watch().listen(
      events.add,
      onError: (Object error) => events.add(error),
    );
    await pumpEventQueue();
    api.event('messages', 'c-1');
    await pumpEventQueue();
    api.listGate = null;
    gate.complete();
    await pumpEventQueue();
    // One reading more for the change, and no third one.
    expect(api.calls.where((call) => call == 'list'), hasLength(2));
    expect(events, [isA<RelayFailure>(), isA<RelayFailure>()]);
    await watching.cancel();
  });

  test('the list ends with the account', () async {
    final done = expectLater(repository.watch(), emitsThrough(emitsDone));
    await pumpEventQueue();
    await api.events.close();
    await done;
  });

  test('calls carry unix seconds, and every refusal has its reason', () async {
    final added = await repository.add(
      text: 'Buy milk',
      dueAt: due.toLocal(),
      conversationId: 'c-1',
      shared: true,
    );
    expect(added.id, _id);
    expect(added.shared, isTrue);
    final offer = ReminderOffer(
      id: _id,
      text: 'Buy milk',
      dueAt: due,
      conversationId: 'c-1',
    );
    await repository.accept(offer);
    await repository.move(_id, due.add(const Duration(hours: 1)));
    expect(api.calls, [
      'add Buy milk 1798720200 c-1 true',
      'accept $_id Buy milk 1798720200 c-1',
      'move $_id 1798723800',
    ]);

    for (final (result, problem) in [
      (bridge.ReminderResult.full, ReminderProblem.full),
      (bridge.ReminderResult.timePast, ReminderProblem.timePast),
      (bridge.ReminderResult.text, ReminderProblem.textTooLong),
      (bridge.ReminderResult.cannotShare, ReminderProblem.cannotShare),
      (bridge.ReminderResult.gone, ReminderProblem.other),
    ]) {
      api.result = result;
      final fails = throwsA(
        isA<ReminderFailure>().having((e) => e.problem, 'problem', problem),
      );
      await expectLater(
        repository.add(text: 'x', dueAt: due, shared: false),
        fails,
      );
      await expectLater(repository.accept(offer), fails);
      await expectLater(repository.move(_id, due), fails);
    }
  });
}
