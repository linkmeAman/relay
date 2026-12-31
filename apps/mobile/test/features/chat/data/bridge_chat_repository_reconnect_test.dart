import 'dart:async';
import 'dart:typed_data';

import 'package:flutter_test/flutter_test.dart';
import 'package:relay/bridge/generated/api.dart' as bridge;
import 'package:relay/bridge/generated/api/chat.dart' as bridge_chat;
import 'package:relay/features/chat/data/bridge_chat_repository.dart';
import 'package:relay/features/chat/data/chat_bridge_api.dart';
import 'package:relay/features/chat/data/chat_models.dart';
import 'package:relay/features/chat/data/chat_repository.dart';
import 'package:relay/services/secure_storage/database_key_store.dart';

bridge_chat.ChatSummary summary({String peerHandle = 'alice'}) {
  return bridge_chat.ChatSummary(
    peerDeleted: false,
    id: 'c-1',
    peerUserId: 'u-2',
    peerHandle: peerHandle,
    lastSequence: BigInt.from(5),
    lastActivity: '2026-12-08T10:05:00Z',
    lastMessageKind: 'none',
    lastMessageState: 'none',
    unreadCount: 0,
    lastReadSequence: BigInt.zero,
    peerDeliveredSequence: BigInt.zero,
    peerReadSequence: BigInt.zero,
  );
}

/// Stands in for the engine: it forgets the chat configuration and ends both
/// bridge streams when it restarts (`services/engine/engine_service.dart`),
/// and it answers `chat_not_configured` until it is configured again.
class _FakeChatBridgeApi implements ChatBridgeApi {
  /// Drafts have a test file of their own.
  @override
  dynamic noSuchMethod(Invocation invocation) => super.noSuchMethod(invocation);

  int configureCalls = 0;
  Object? configureError;
  bool configured = false;

  List<bridge_chat.ChatSummary> summaries = [];
  int changesCalls = 0;
  int statesCalls = 0;

  StreamController<bridge_chat.ChatChangeEvent> _changes =
      StreamController<bridge_chat.ChatChangeEvent>.broadcast();
  StreamController<bridge_chat.ChatSyncState> _states =
      StreamController<bridge_chat.ChatSyncState>.broadcast();

  /// Simulates the engine shutting down and starting again.
  void restart() {
    configured = false;
    _changes.close();
    _states.close();
    _changes = StreamController<bridge_chat.ChatChangeEvent>.broadcast();
    _states = StreamController<bridge_chat.ChatSyncState>.broadcast();
  }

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

  void _requireConfiguration() {
    if (!configured) {
      throw const bridge.BridgeError(
        code: 'chat_not_configured',
        message: 'the engine holds no chat configuration',
      );
    }
  }

  @override
  Future<void> configure({
    required String dataDir,
    required List<int> dbKey,
  }) async {
    configureCalls += 1;
    final error = configureError;
    if (error != null) throw error;
    configured = true;
  }

  @override
  Future<bridge_chat.ChatOpenOutcome> openOutcome() async {
    _requireConfiguration();
    return bridge_chat.ChatOpenOutcome(
      recovered: false,
      pendingRestored: BigInt.zero,
      pendingLost: BigInt.zero,
    );
  }

  @override
  Future<List<bridge_chat.ChatSummary>> conversations() async {
    _requireConfiguration();
    return summaries;
  }

  @override
  Future<void> refreshConversations() async {
    _requireConfiguration();
  }

  @override
  Future<bridge_chat.ChatSummary?> conversation(String conversationId) async {
    _requireConfiguration();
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
    _requireConfiguration();
  }

  @override
  Future<String> openDirect(String handle) async {
    _requireConfiguration();
    return 'c-1';
  }

  @override
  Future<List<bridge_chat.ChatMessageV2>> messages({
    required String conversationId,
    BigInt? before,
    required int limit,
  }) async {
    _requireConfiguration();
    return [];
  }

  @override
  Future<String> send({
    required String conversationId,
    required String body,
  }) async {
    _requireConfiguration();
    return 'client-1';
  }

  @override
  Future<List<bridge_chat.PendingMessage>> pending(
    String conversationId,
  ) async {
    _requireConfiguration();
    return [];
  }

  @override
  Future<void> retry({
    required String conversationId,
    required String clientMessageId,
  }) async {
    _requireConfiguration();
  }

  @override
  Future<void> discard({
    required String conversationId,
    required String clientMessageId,
  }) async {
    _requireConfiguration();
  }

  @override
  Stream<bridge_chat.ChatChangeEvent> changes() {
    changesCalls += 1;
    return _changes.stream;
  }

  @override
  Stream<bridge_chat.ChatSyncState> states() {
    statesCalls += 1;
    return _states.stream;
  }

  @override
  Future<void> reconnect() async {}

  @override
  Future<String> currentUserId() async {
    _requireConfiguration();
    return 'u-1';
  }

  @override
  Future<String> lookupUserId(String handle) async {
    _requireConfiguration();
    return 'u-2';
  }

  @override
  Future<String?> cachedMyHandle() async => 'me';

  @override
  Future<String> refreshMyHandle() async => 'me';
}

class _FakeKeyStore implements DatabaseKeyStore {
  final Uint8List key = Uint8List.fromList(
    List<int>.generate(32, (index) => index),
  );

  int reads = 0;

  @override
  Future<Uint8List> readOrCreate() async {
    reads += 1;
    return Uint8List.fromList(key);
  }

  @override
  Future<void> delete() async {}
}

/// Records every backoff wait and returns at once, unless the test gates it.
class _RetryDelay {
  final List<Duration> delays = [];
  final List<Completer<void>> pending = [];

  bool gated = false;

  Future<void> call(Duration delay) {
    delays.add(delay);
    if (!gated) return Future<void>.value();
    final completer = Completer<void>();
    pending.add(completer);
    return completer.future;
  }
}

/// The timeline's messages alone, for tests about what a window holds.
extension on BridgeChatRepository {
  Stream<List<ChatMessage>> watchMessageList(String conversationId) =>
      watchMessages(conversationId).map((window) => window.messages);
}

void main() {
  late _FakeChatBridgeApi api;
  late _FakeKeyStore keyStore;
  late _RetryDelay delay;
  late BridgeChatRepository repository;

  setUp(() {
    api = _FakeChatBridgeApi();
    keyStore = _FakeKeyStore();
    delay = _RetryDelay();
    repository = BridgeChatRepository(
      api: api,
      keyStore: keyStore,
      dataDirectory: () async => '/tmp/relay-chat-test',
      retryDelay: delay.call,
    );
  });

  tearDown(() => api.dispose());

  test('configures the engine again for a call after a restart', () async {
    api.summaries = [summary()];

    expect(await repository.watchConversations().first, hasLength(1));
    expect(api.configureCalls, 1);
    expect(keyStore.reads, 1);

    api.restart();
    api.summaries = [summary(peerHandle: 'bob')];

    final conversations = await repository.watchConversations().first;
    expect(conversations.single.peerHandle, 'bob');
    expect(api.configureCalls, 2);
    expect(keyStore.reads, 1);

    // The engine now holds the configuration, so the next call reuses it.
    expect(await repository.watchConversations().first, hasLength(1));
    expect(api.configureCalls, 2);
    expect(delay.delays, isEmpty);
  });

  test('resubscribes and reloads watchers when the engine restarts', () async {
    api.summaries = [summary()];

    final events = <List<ConversationSummary>>[];
    final subscription = repository.watchConversations().listen(events.add);
    await pumpEventQueue();
    expect(events, hasLength(1));
    expect(api.configureCalls, 1);
    expect(api.changesCalls, 1);

    api.restart();
    await pumpEventQueue();

    expect(api.configureCalls, 2);
    expect(api.changesCalls, 2);
    expect(delay.delays, [const Duration(milliseconds: 250)]);
    // The synthetic resync made the open watcher reload.
    expect(events, hasLength(2));
    expect(events.last.single.peerHandle, 'alice');

    // The resubscribed stream keeps delivering engine events.
    api.summaries = [summary(peerHandle: 'bob')];
    api.emitChange('conversations');
    await pumpEventQueue();
    expect(events, hasLength(3));
    expect(events.last.single.peerHandle, 'bob');

    await subscription.cancel();
  });

  test('watchConversation reads again after a restart, and loses nothing '
      'meanwhile', () async {
    api.summaries = [summary()];
    final events = <Object?>[];
    final subscription = repository
        .watchConversation('c-1')
        .listen((chat) => events.add(chat?.peerHandle), onError: events.add);
    addTearDown(subscription.cancel);
    await pumpEventQueue();
    expect(events, ['alice']);

    api.summaries = [summary(peerHandle: 'bob')];
    api.restart();
    await pumpEventQueue();
    expect(events, ['alice', 'bob']);

    api.summaries = [summary(peerHandle: 'carol')];
    api.emitChange('conversations');
    await pumpEventQueue();
    expect(events, ['alice', 'bob', 'carol']);
  });

  test('watchMessages reloads its window after a restart', () async {
    final messages = <List<ChatMessage>>[];
    final subscription = repository
        .watchMessageList('c-1')
        .listen(messages.add);
    await pumpEventQueue();
    expect(messages, hasLength(1));
    expect(api.configureCalls, 1);

    api.restart();
    await pumpEventQueue();

    expect(api.configureCalls, 2);
    expect(api.changesCalls, 2);
    expect(messages, hasLength(2));

    await subscription.cancel();
  });

  test('watchConnection reports the restart and reconnects', () async {
    final phases = <ConnectionPhase>[];
    final subscription = repository.watchConnection().listen(phases.add);
    await pumpEventQueue();
    expect(api.configureCalls, 1);
    expect(api.statesCalls, 1);

    api.emitState('catching_up');
    await pumpEventQueue();
    expect(phases, [ConnectionPhase.updating]);

    api.restart();
    await pumpEventQueue();
    expect(phases, [ConnectionPhase.updating, ConnectionPhase.offline]);
    expect(api.configureCalls, 2);
    expect(api.statesCalls, 2);

    api.emitState('live');
    await pumpEventQueue();
    expect(phases, [
      ConnectionPhase.updating,
      ConnectionPhase.offline,
      ConnectionPhase.live,
    ]);

    await subscription.cancel();
  });

  test('a cancelled watcher stops the resubscription', () async {
    delay.gated = true;

    final subscription = repository.watchConversations().listen((_) {});
    await pumpEventQueue();
    expect(api.changesCalls, 1);

    api.restart();
    await pumpEventQueue();
    expect(delay.pending, hasLength(1));

    await subscription.cancel();
    delay.pending.removeAt(0).complete();
    await pumpEventQueue();

    expect(api.configureCalls, 1);
    expect(api.changesCalls, 1);
  });

  test('a cancelled watchConnection stops the resubscription', () async {
    delay.gated = true;

    final subscription = repository.watchConnection().listen((_) {});
    await pumpEventQueue();
    expect(api.statesCalls, 1);

    api.restart();
    await pumpEventQueue();
    expect(delay.pending, hasLength(1));

    await subscription.cancel();
    delay.pending.removeAt(0).complete();
    await pumpEventQueue();

    expect(api.configureCalls, 1);
    expect(api.statesCalls, 1);
  });

  test('retries with capped backoff while configure fails', () async {
    delay.gated = true;
    api.summaries = [summary()];

    final events = <List<ConversationSummary>>[];
    final subscription = repository.watchConversations().listen(events.add);
    await pumpEventQueue();
    expect(events, hasLength(1));

    api.configureError = const bridge.BridgeError(
      code: 'network',
      message: 'offline',
    );
    api.restart();
    await pumpEventQueue();

    const backoff = [
      Duration(milliseconds: 250),
      Duration(milliseconds: 500),
      Duration(seconds: 1),
      Duration(seconds: 2),
      Duration(seconds: 5),
      Duration(seconds: 5),
    ];
    for (final wait in backoff) {
      expect(delay.delays.last, wait);
      delay.pending.removeAt(0).complete();
      await pumpEventQueue();
    }
    expect(api.changesCalls, 1);
    expect(events, hasLength(1));

    api.configureError = null;
    delay.pending.removeAt(0).complete();
    await pumpEventQueue();
    expect(api.changesCalls, 2);
    expect(events, hasLength(2));

    // A successful resubscription resets the backoff.
    api.restart();
    await pumpEventQueue();
    expect(delay.delays.last, const Duration(milliseconds: 250));
    delay.pending.removeAt(0).complete();
    await pumpEventQueue();
    expect(api.changesCalls, 3);

    await subscription.cancel();
  });
}
