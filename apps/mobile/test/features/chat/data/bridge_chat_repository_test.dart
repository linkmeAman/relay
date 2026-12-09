import 'dart:async';
import 'dart:typed_data';

import 'package:flutter_test/flutter_test.dart';
import 'package:relay/bridge/generated/api.dart' as bridge;
import 'package:relay/bridge/generated/api/chat.dart' as bridge_chat;
import 'package:relay/core/errors/relay_failure.dart';
import 'package:relay/features/chat/data/bridge_chat_repository.dart';
import 'package:relay/features/chat/data/chat_bridge_api.dart';
import 'package:relay/features/chat/data/chat_models.dart';
import 'package:relay/features/chat/data/chat_repository.dart';
import 'package:relay/services/secure_storage/database_key_store.dart';

bridge_chat.ChatSummary summary({
  String id = 'c-1',
  String peerHandle = 'alice',
  int lastSequence = 5,
  String lastActivity = '2026-12-08T10:05:00Z',
  String? preview,
  String kind = 'none',
  String state = 'none',
  int unreadCount = 0,
  int lastReadSequence = 0,
}) {
  return bridge_chat.ChatSummary(
    id: id,
    peerUserId: 'u-2',
    peerHandle: peerHandle,
    lastSequence: BigInt.from(lastSequence),
    lastActivity: lastActivity,
    lastMessagePreview: preview,
    lastMessageKind: kind,
    lastMessageState: state,
    unreadCount: unreadCount,
    lastReadSequence: BigInt.from(lastReadSequence),
  );
}

bridge_chat.ChatMessage confirmed({
  String id = 'm-1',
  int sequence = 1,
  bool mine = true,
  String body = 'hello',
  String createdAt = '2026-12-08T10:04:00Z',
  bool parked = false,
}) {
  return bridge_chat.ChatMessage(
    id: id,
    sequence: BigInt.from(sequence),
    senderIsSelf: mine,
    body: body,
    createdAt: createdAt,
    parked: parked,
  );
}

bridge_chat.PendingMessage pendingRow({
  String clientMessageId = 'p-1',
  String conversationId = 'c-1',
  String body = 'outbox',
  String createdAt = '2026-12-08T10:06:00Z',
  String status = 'pending',
  String? lastError,
}) {
  return bridge_chat.PendingMessage(
    clientMessageId: clientMessageId,
    conversationId: conversationId,
    body: body,
    createdAt: createdAt,
    status: status,
    lastError: lastError,
  );
}

class _FakeChatBridgeApi implements ChatBridgeApi {
  final StreamController<bridge_chat.ChatChangeEvent> _changes =
      StreamController<bridge_chat.ChatChangeEvent>.broadcast();
  final StreamController<bridge_chat.ChatSyncState> _states =
      StreamController<bridge_chat.ChatSyncState>.broadcast();

  int configureCalls = 0;
  String? dataDir;
  List<int>? dbKey;
  Object? configureError;

  List<bridge_chat.ChatSummary> summaries = [];
  final List<({String conversationId, BigInt upToSequence})> markedRead = [];
  int refreshCalls = 0;
  Object? refreshError;

  /// Confirmed history, newest first.
  List<bridge_chat.ChatMessage> history = [];
  List<bridge_chat.PendingMessage> pendingRows = [];

  /// Every `messages` call, in order.
  final List<({BigInt? before, int limit})> pages = [];

  String openDirectResult = 'c-1';
  String? openedHandle;
  final List<({String conversationId, String body})> sent = [];
  final List<({String conversationId, String clientMessageId})> retried = [];
  Object? sendError;

  String selfUserId = 'u-1';
  Map<String, String> userIds = {'me': 'u-1', 'alice': 'u-2'};

  void emitChange(String kind, {String? conversationId}) {
    _changes.add(
      bridge_chat.ChatChangeEvent(kind: kind, conversationId: conversationId),
    );
  }

  void emitState(String state) {
    _states.add(bridge_chat.ChatSyncState(state: state));
  }

  Future<void> dispose() async {
    await _changes.close();
    await _states.close();
  }

  @override
  Future<void> configure({
    required String dataDir,
    required List<int> dbKey,
  }) async {
    configureCalls += 1;
    this.dataDir = dataDir;
    this.dbKey = dbKey;
    final error = configureError;
    if (error != null) throw error;
  }

  @override
  Future<List<bridge_chat.ChatSummary>> conversations() async => summaries;

  @override
  Future<bridge_chat.ChatSummary?> conversation(String conversationId) async {
    for (final row in summaries) {
      if (row.id == conversationId) return row;
    }
    return null;
  }

  @override
  Future<void> markRead({
    required String conversationId,
    required BigInt upToSequence,
  }) async {
    markedRead.add((
      conversationId: conversationId,
      upToSequence: upToSequence,
    ));
  }

  @override
  Future<void> refreshConversations() async {
    refreshCalls += 1;
    final error = refreshError;
    if (error != null) throw error;
  }

  @override
  Future<String> openDirect(String handle) async {
    openedHandle = handle;
    return openDirectResult;
  }

  @override
  Future<List<bridge_chat.ChatMessage>> messages({
    required String conversationId,
    BigInt? before,
    required int limit,
  }) async {
    pages.add((before: before, limit: limit));
    final found = before == null
        ? 0
        : history.indexWhere((message) => message.sequence == before) + 1;
    final from = found < 0 ? 0 : found;
    final to = from + limit < history.length ? from + limit : history.length;
    return history.sublist(from, to);
  }

  @override
  Future<List<bridge_chat.PendingMessage>> pending(
    String conversationId,
  ) async => pendingRows;

  @override
  Future<String> send({
    required String conversationId,
    required String body,
  }) async {
    final error = sendError;
    if (error != null) throw error;
    sent.add((conversationId: conversationId, body: body));
    return 'client-1';
  }

  @override
  Future<void> retry({
    required String conversationId,
    required String clientMessageId,
  }) async {
    retried.add((
      conversationId: conversationId,
      clientMessageId: clientMessageId,
    ));
  }

  @override
  Stream<bridge_chat.ChatChangeEvent> changes() => _changes.stream;

  @override
  Stream<bridge_chat.ChatSyncState> states() => _states.stream;

  @override
  Future<String> currentUserId() async => selfUserId;

  @override
  Future<String> lookupUserId(String handle) async {
    final userId = userIds[handle];
    if (userId == null) {
      throw const bridge.BridgeError(
        code: 'not_found',
        message: 'no account holds this handle',
      );
    }
    return userId;
  }
}

class _FakeKeyStore implements DatabaseKeyStore {
  final Uint8List key = Uint8List.fromList(
    List<int>.generate(32, (index) => index),
  );

  /// When set, `readOrCreate` stays pending until the test completes it,
  /// so concurrent first calls are genuinely in flight together.
  Completer<void>? gate;

  @override
  Future<Uint8List> readOrCreate() async {
    final pending = gate;
    if (pending != null) await pending.future;
    return Uint8List.fromList(key);
  }

  @override
  Future<void> delete() async {}
}

void main() {
  late _FakeChatBridgeApi api;
  late _FakeKeyStore keyStore;
  late BridgeChatRepository repository;

  setUp(() {
    api = _FakeChatBridgeApi();
    keyStore = _FakeKeyStore();
    repository = BridgeChatRepository(
      api: api,
      keyStore: keyStore,
      dataDirectory: () async => '/tmp/relay-chat-test',
    );
  });

  tearDown(() => api.dispose());

  test('maps summaries, confirmed messages, and pending rows', () async {
    api.summaries = [summary()];
    api.history = [
      confirmed(id: 'm-2', sequence: 2, body: 'hello'),
      confirmed(id: 'm-1', sequence: 1, mine: false, parked: true),
    ];
    api.pendingRows = [
      pendingRow(status: 'failed', lastError: 'not reachable'),
    ];

    final conversations = await repository.watchConversations().first;
    expect(conversations, hasLength(1));
    final conversation = conversations.single;
    expect(conversation.id, 'c-1');
    expect(conversation.peerHandle, 'alice');
    expect(
      conversation.lastActivityAt,
      DateTime.utc(2026, 12, 8, 10, 5).toLocal(),
    );
    expect(conversation.lastMessagePreview, isNull);
    expect(conversation.unreadCount, 0);

    final messages = await repository.watchMessages('c-1').first;
    expect(messages.map((message) => message.clientMessageId).toList(), [
      'p-1',
      'm-2',
      'm-1',
    ]);

    final failed = messages.first;
    expect(failed.id, 'p-1');
    expect(failed.conversationId, 'c-1');
    expect(failed.senderIsMe, isTrue);
    expect(failed.text, 'outbox');
    expect(failed.sequence, isNull);
    expect(failed.status, ChatMessageStatus.failed);
    expect(failed.sentAt, DateTime.utc(2026, 12, 8, 10, 6).toLocal());

    final sent = messages[1];
    expect(sent.id, 'm-2');
    expect(sent.clientMessageId, 'm-2');
    expect(sent.conversationId, 'c-1');
    expect(sent.senderIsMe, isTrue);
    expect(sent.text, 'hello');
    expect(sent.sequence, 2);
    expect(sent.status, ChatMessageStatus.sent);
    expect(sent.parked, isFalse);
    expect(sent.sentAt, DateTime.utc(2026, 12, 8, 10, 4).toLocal());

    final parked = messages.last;
    expect(parked.senderIsMe, isFalse);
    expect(parked.text, isNull);
    expect(parked.parked, isTrue);
    expect(parked.status, ChatMessageStatus.sent);
  });

  test('orders pending newest first before confirmed and dedupes', () async {
    api.history = [
      confirmed(id: 'm-2', sequence: 2),
      confirmed(id: 'm-1', sequence: 1),
    ];
    api.pendingRows = [
      pendingRow(clientMessageId: 'p-old', createdAt: '2026-12-08T10:01:00Z'),
      pendingRow(clientMessageId: 'p-new', createdAt: '2026-12-08T10:02:00Z'),
      // Already accepted by the engine, so the confirmed row wins.
      pendingRow(clientMessageId: 'm-1', createdAt: '2026-12-08T10:00:00Z'),
    ];

    final messages = await repository.watchMessages('c-1').first;

    expect(messages.map((message) => message.clientMessageId).toList(), [
      'p-new',
      'p-old',
      'm-2',
      'm-1',
    ]);
    expect(messages.first.status, ChatMessageStatus.pending);
  });

  test('configures the engine once for concurrent first calls', () async {
    keyStore.gate = Completer<void>();

    final self = repository.isSelf('me');
    final other = repository.isSelf('alice');
    await pumpEventQueue(times: 5);
    expect(api.configureCalls, 0);

    keyStore.gate!.complete();
    keyStore.gate = null;

    expect(await self, isTrue);
    expect(await other, isFalse);
    expect(api.configureCalls, 1);
    expect(api.dataDir, '/tmp/relay-chat-test');
    expect(api.dbKey, keyStore.key);

    expect(await repository.isSelf('me'), isTrue);
    expect(api.configureCalls, 1);
  });

  test('re-runs configure on the next call after a failure', () async {
    api.configureError = const bridge.BridgeError(
      code: 'network',
      message: 'offline',
    );

    await expectLater(
      repository.watchConversations().first,
      throwsA(
        isA<RelayFailure>().having(
          (failure) => failure.code,
          'code',
          RelayErrorCode.network,
        ),
      ),
    );
    expect(api.configureCalls, 1);

    api.configureError = null;
    api.summaries = [summary()];

    expect(await repository.watchConversations().first, hasLength(1));
    expect(api.configureCalls, 2);
  });

  test(
    'refreshes conversations once and re-emits on each change kind',
    () async {
      api.summaries = [summary()];
      api.refreshError = const bridge.BridgeError(
        code: 'network',
        message: 'offline',
      );

      final events = <List<ConversationSummary>>[];
      final subscription = repository.watchConversations().listen(events.add);
      await pumpEventQueue();
      expect(events, hasLength(1));
      expect(api.refreshCalls, 1);

      api.emitChange('pending', conversationId: 'c-1');
      await pumpEventQueue();
      expect(events, hasLength(1));

      api.emitChange('conversations');
      await pumpEventQueue();
      expect(events, hasLength(2));

      api.emitChange('messages', conversationId: 'c-1');
      await pumpEventQueue();
      expect(events, hasLength(3));

      api.emitChange('resync_all');
      await pumpEventQueue();
      expect(events, hasLength(4));

      final second = repository.watchConversations().listen((_) {});
      await pumpEventQueue();
      expect(api.refreshCalls, 1);

      await subscription.cancel();
      await second.cancel();
    },
  );

  test(
    're-emits messages only for its own conversation and pending changes',
    () async {
      api.history = [confirmed()];
      api.pendingRows = [pendingRow()];

      final events = <List<ChatMessage>>[];
      final subscription = repository.watchMessages('c-1').listen(events.add);
      await pumpEventQueue();
      expect(events, hasLength(1));
      expect(events.single, hasLength(2));

      api.emitChange('conversations');
      api.emitChange('messages', conversationId: 'c-2');
      api.emitChange('pending', conversationId: 'c-2');
      await pumpEventQueue();
      expect(events, hasLength(1));

      api.emitChange('messages', conversationId: 'c-1');
      await pumpEventQueue();
      expect(events, hasLength(2));

      api.emitChange('pending', conversationId: 'c-1');
      await pumpEventQueue();
      expect(events, hasLength(3));

      api.emitChange('resync_all');
      await pumpEventQueue();
      expect(events, hasLength(4));

      await subscription.cancel();
    },
  );

  test(
    'loadOlder pages before the oldest sequence and grows the window',
    () async {
      api.history = List<bridge_chat.ChatMessage>.generate(
        60,
        (index) => confirmed(id: 'm-${60 - index}', sequence: 60 - index),
      );

      final events = <List<ChatMessage>>[];
      final subscription = repository.watchMessages('c-1').listen(events.add);
      await pumpEventQueue();
      expect(events.single, hasLength(50));
      expect(events.single.last.sequence, 11);

      await repository.loadOlder('c-1');
      await pumpEventQueue();

      expect(api.pages, [
        (before: null, limit: 50),
        (before: null, limit: 50),
        (before: BigInt.from(11), limit: 50),
        (before: null, limit: 60),
      ]);
      expect(events, hasLength(2));
      expect(events.last, hasLength(60));
      expect(events.last.last.sequence, 1);

      // Nothing older is left, so the window stays put.
      await repository.loadOlder('c-1');
      await pumpEventQueue();
      expect(events, hasLength(2));
      expect(events.last, hasLength(60));

      await subscription.cancel();
    },
  );

  test('loadOlder does nothing before any message is confirmed', () async {
    api.pendingRows = [pendingRow()];

    final events = <List<ChatMessage>>[];
    final subscription = repository.watchMessages('c-1').listen(events.add);
    await pumpEventQueue();
    expect(events.single, hasLength(1));

    await repository.loadOlder('c-1');
    await pumpEventQueue();

    // Only the window read: nothing older was requested.
    expect(events, hasLength(1));
    expect(api.pages, hasLength(2));

    await subscription.cancel();
  });

  test('watchConnection maps every engine sync state', () async {
    final phases = <ConnectionPhase>[];
    final subscription = repository.watchConnection().listen(phases.add);
    await pumpEventQueue();
    expect(phases, isEmpty);
    expect(api.configureCalls, 1);

    api.emitState('connecting');
    await pumpEventQueue();
    expect(phases, [ConnectionPhase.connecting]);

    api.emitState('catching_up');
    await pumpEventQueue();
    expect(phases, [ConnectionPhase.connecting, ConnectionPhase.updating]);

    api.emitState('live');
    await pumpEventQueue();
    expect(phases.last, ConnectionPhase.live);

    api.emitState('offline');
    await pumpEventQueue();
    expect(phases.last, ConnectionPhase.offline);

    api.emitState('reset_required');
    await pumpEventQueue();
    expect(phases.last, ConnectionPhase.updating);

    api.emitState('signed_out');
    await pumpEventQueue();
    expect(phases.last, ConnectionPhase.offline);

    api.emitState('update_required');
    await pumpEventQueue();
    expect(phases.last, ConnectionPhase.updateRequired);

    await subscription.cancel();
  });

  test('isSelf compares the handle owner with the signed-in account', () async {
    expect(await repository.isSelf('me'), isTrue);
    expect(await repository.isSelf('alice'), isFalse);
    expect(await repository.isSelf('newcomer'), isFalse);
  });

  test(
    'openDirect finds the opened conversation or builds a summary',
    () async {
      api.summaries = [summary()];

      final opened = await repository.openDirect('alice');
      expect(api.openedHandle, 'alice');
      expect(opened.id, 'c-1');
      expect(opened.peerHandle, 'alice');
      expect(opened.lastActivityAt, DateTime.utc(2026, 12, 8, 10, 5).toLocal());

      api.openDirectResult = 'c-9';
      final fresh = await repository.openDirect('bob');
      expect(fresh.id, 'c-9');
      expect(fresh.peerHandle, 'bob');
      expect(fresh.lastMessagePreview, isNull);
      expect(fresh.unreadCount, 0);
    },
  );

  test('maps the ADR-032 summary fields of every kind and state', () async {
    api.summaries = [
      summary(
        id: 'c-1',
        preview: 'See you at 12',
        kind: 'peer',
        state: 'sent',
        unreadCount: 999,
        lastSequence: 1200,
        lastReadSequence: 3,
      ),
      summary(id: 'c-2', preview: 'outbox', kind: 'self', state: 'pending'),
      summary(id: 'c-3', preview: 'oops', kind: 'self', state: 'failed'),
      summary(id: 'c-4', kind: 'parked', state: 'sent'),
      summary(id: 'c-5'),
      // A kind or state from a newer engine shows as an empty preview.
      summary(id: 'c-6', preview: 'x', kind: 'poll', state: 'queued'),
    ];

    final rows = await repository.watchConversations().first;

    final peer = rows[0];
    expect(peer.lastMessagePreview, 'See you at 12');
    expect(peer.previewKind, PreviewKind.peer);
    expect(peer.previewState, PreviewState.sent);
    expect(peer.unreadCount, 999);
    expect(peer.lastSequence, 1200);
    expect(peer.lastReadSequence, 3);
    expect(rows.skip(1).map((row) => (row.previewKind, row.previewState)), [
      (PreviewKind.self, PreviewState.pending),
      (PreviewKind.self, PreviewState.failed),
      (PreviewKind.parked, PreviewState.sent),
      (PreviewKind.none, PreviewState.none),
      (PreviewKind.none, PreviewState.none),
    ]);
    expect(rows[3].lastMessagePreview, isNull);
    expect(rows[4].lastMessagePreview, isNull);
  });

  test('conversation looks one summary up and is null when unknown', () async {
    api.summaries = [summary(id: 'c-1', unreadCount: 2, lastReadSequence: 3)];

    final found = await repository.conversation('c-1');
    expect(found?.peerHandle, 'alice');
    expect(found?.unreadCount, 2);
    expect(found?.lastReadSequence, 3);
    expect(await repository.conversation('c-404'), isNull);
  });

  test('markRead passes the sequence to the bridge as is', () async {
    await repository.markRead('c-1', 7);

    expect(api.markedRead.single.conversationId, 'c-1');
    expect(api.markedRead.single.upToSequence, BigInt.from(7));
  });

  test('pending RFC3339 millisecond timestamps parse exactly', () async {
    api.pendingRows = [pendingRow(createdAt: '2026-12-09T10:00:04.987Z')];

    final messages = await repository.watchMessages('c-1').first;

    expect(
      messages.single.sentAt,
      DateTime.utc(2026, 12, 9, 10, 0, 4, 987).toLocal(),
    );
    expect(messages.single.sentAt.isUtc, isFalse);
  });

  test('send and retry reach the bridge and map bridge errors', () async {
    await repository.send('c-1', 'hello');
    expect(api.sent.single.conversationId, 'c-1');
    expect(api.sent.single.body, 'hello');

    await repository.retry('c-1', 'p-1');
    expect(api.retried.single.conversationId, 'c-1');
    expect(api.retried.single.clientMessageId, 'p-1');

    api.sendError = const bridge.BridgeError(
      code: 'unauthorized',
      message: 'session expired',
    );
    await expectLater(
      repository.send('c-1', 'again'),
      throwsA(
        isA<RelayFailure>().having(
          (failure) => failure.code,
          'code',
          RelayErrorCode.unauthorized,
        ),
      ),
    );
  });
}
