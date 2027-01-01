import 'dart:async';
import 'dart:io';

import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:relay/bridge/generated/api.dart' as bridge;
import 'package:relay/bridge/generated/api/chat.dart' as bridge_chat;
import 'package:relay/bridge/generated/api/draft.dart' as bridge_draft;
import 'package:relay/core/errors/relay_failure.dart';
import 'package:relay/features/chat/data/bridge_chat_repository.dart';
import 'package:relay/features/chat/data/chat_bridge_api.dart';
import 'package:relay/features/chat/data/chat_models.dart';
import 'package:relay/features/chat/data/chat_repository.dart';
import 'package:relay/features/chat/data/saved_messages_repository.dart';
import 'package:relay/features/chat/domain/saved_message.dart';
import 'package:relay/features/chat/presentation/screens/conversation_screen.dart';
import 'package:relay/services/secure_storage/database_key_store.dart';

import '../../../support/pump.dart';
import '../../../support/saved_messages_fake.dart';

bridge_chat.ChatSummary summary({
  String id = 'c-1',
  String peerHandle = 'alice',
  bool peerDeleted = false,
  int lastSequence = 5,
  String lastActivity = '2026-12-08T10:05:00Z',
  String? createdAt,
  String? preview,
  String kind = 'none',
  String state = 'none',
  int unreadCount = 0,
  int lastReadSequence = 0,
  String? draft,
}) {
  return bridge_chat.ChatSummary(
    peerDeleted: peerDeleted,
    id: id,
    peerUserId: 'u-2',
    peerHandle: peerHandle,
    lastSequence: BigInt.from(lastSequence),
    lastActivity: lastActivity,
    createdAt: createdAt,
    lastMessagePreview: preview,
    lastMessageKind: kind,
    lastMessageState: state,
    unreadCount: unreadCount,
    lastReadSequence: BigInt.from(lastReadSequence),
    peerDeliveredSequence: BigInt.zero,
    peerReadSequence: BigInt.zero,
    draftPreview: draft,
  );
}

bridge_chat.ChatMessageV2 confirmed({
  String id = 'm-1',
  String? clientMessageId,
  int sequence = 1,
  bool mine = true,
  String body = 'hello',
  String createdAt = '2026-12-08T10:04:00Z',
  bool parked = false,
  bool saved = false,
  String? status = 'sent',
}) {
  return bridge_chat.ChatMessageV2(
    id: id,
    clientMessageId: clientMessageId ?? id,
    sequence: BigInt.from(sequence),
    senderIsSelf: mine,
    status: status,
    body: body,
    createdAt: createdAt,
    parked: parked,
    saved: saved,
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
  /// Drafts have a test file of their own.
  @override
  dynamic noSuchMethod(Invocation invocation) => super.noSuchMethod(invocation);

  /// What the engine does with a save, set per test.
  void Function(String text, {required bool leaving})? onSaveDraft;

  @override
  Future<bridge_draft.DraftSaveResult> saveDraft({
    required String conversationId,
    required BigInt ticket,
    required String text,
    required bool leaving,
  }) async {
    onSaveDraft?.call(text, leaving: leaving);
    return bridge_draft.DraftSaveResult.saved;
  }

  /// Every call about saved messages, in order.
  final List<String> savedCalls = [];

  /// Thrown by every call about saved messages while set.
  Object? savedError;

  /// When set, the next of those calls waits on it.
  Completer<void>? savedGate;
  bridge_chat.SavedMessages savedPage = const bridge_chat.SavedMessages(
    items: [],
    unavailable: [],
  );
  bridge_chat.SaveMessageOutcome saveOutcome =
      bridge_chat.SaveMessageOutcome.saved;

  /// What the pages of a load answer, one for each call.
  List<bridge_chat.LoadSavedMessageOutcome> loadOutcomes = [];
  List<bridge_chat.ChatMessageV2>? backTo;

  Future<void> _saved(String call) async {
    savedCalls.add(call);
    final gate = savedGate;
    savedGate = null;
    await gate?.future;
    final error = savedError;
    if (error != null) throw error;
  }

  @override
  Future<bridge_chat.SavedMessages> savedMessages({
    String? conversationId,
    String? query,
  }) async {
    await _saved('list $conversationId $query');
    return savedPage;
  }

  @override
  Future<bridge_chat.SaveMessageOutcome> saveMessage(
    String conversationId,
    String messageId,
  ) async {
    await _saved('save $conversationId $messageId');
    return saveOutcome;
  }

  @override
  Future<void> unsaveMessage(String messageId) => _saved('unsave $messageId');

  @override
  Future<bridge_chat.LoadSavedMessageOutcome> loadSavedMessage(
    String conversationId,
    String messageId,
  ) async {
    await _saved('load $conversationId $messageId');
    return loadOutcomes.removeAt(0);
  }

  @override
  Future<List<bridge_chat.ChatMessageV2>?> messagesBackTo(
    String conversationId,
    String messageId,
  ) async {
    await _saved('back to $conversationId $messageId');
    return backTo;
  }

  final StreamController<bridge_chat.ChatChangeEvent> _changes =
      StreamController<bridge_chat.ChatChangeEvent>.broadcast();
  final StreamController<bridge_chat.ChatSyncState> _states =
      StreamController<bridge_chat.ChatSyncState>.broadcast();

  int configureCalls = 0;
  String? dataDir;
  List<int>? dbKey;
  Object? configureError;

  /// When set, `configure` waits on it.
  Completer<void>? configureGate;

  List<bridge_chat.ChatSummary> summaries = [];
  List<bridge_chat.ChatSummary>? serverSummaries;
  final List<({String conversationId, BigInt upToSequence})> markedRead = [];
  int refreshCalls = 0;
  Object? refreshError;
  Completer<void>? refreshGate;
  Completer<void>? refreshStarted;

  /// Confirmed history, newest first.
  List<bridge_chat.ChatMessageV2> history = [];
  List<bridge_chat.PendingMessage> pendingRows = [];

  /// Every `messages` call, in order.
  final List<({BigInt? before, int limit})> pages = [];

  /// Thrown by every `messages` call while set, like a failed backfill.
  Object? historyError;

  /// Runs as a `messages` call starts, before it reads [history].
  void Function(BigInt? before)? onMessages;

  /// Runs as a `pending` call starts, before it reads [pendingRows].
  void Function()? onPending;

  /// When set, the next `messages` call waits on it after reading its page.
  Completer<void>? messagesGate;
  Completer<void>? messagesStarted;

  /// When set, `pending` and `conversations` wait on it.
  Completer<void>? readGate;
  Completer<void>? readStarted;
  Completer<void>? olderPageGate;
  Completer<void>? olderPageStarted;

  String openDirectResult = 'c-1';
  String? openedHandle;

  /// When set, `openDirect` waits on it before it answers.
  Completer<void>? openDirectGate;
  final List<({String conversationId, String body})> sent = [];
  final List<({String conversationId, String clientMessageId})> retried = [];
  Object? sendError;

  /// What the engine does after storing a send or a retry, set per test.
  void Function(String conversationId, String body)? onSend;
  void Function(String conversationId, String clientMessageId)? onRetry;

  String selfUserId = 'u-1';
  Map<String, String> userIds = {'me': 'u-1', 'alice': 'u-2'};
  bridge.BridgeError? lookupError;
  bridge_chat.ChatOpenOutcome openOutcomeResult = bridge_chat.ChatOpenOutcome(
    recovered: false,
    pendingRestored: BigInt.zero,
    pendingLost: BigInt.zero,
  );
  Object? openOutcomeError;
  Future<bridge_chat.ChatOpenOutcome> Function()? onOpenOutcome;
  int openOutcomeCalls = 0;
  int conversationsCalls = 0;
  Object? conversationsError;
  int conversationCalls = 0;
  int changesCalls = 0;
  int statesCalls = 0;
  int lookupCalls = 0;
  int cachedHandleCalls = 0;

  void emitChange(String kind, {String? conversationId}) {
    _changes.add(
      bridge_chat.ChatChangeEvent(kind: kind, conversationId: conversationId),
    );
  }

  /// Whether anything still listens to one of the engine's streams.
  bool get isFollowed => _changes.hasListener || _states.hasListener;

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
    await configureGate?.future;
    final error = configureError;
    if (error != null) throw error;
  }

  @override
  Future<bridge_chat.ChatOpenOutcome> openOutcome() async {
    openOutcomeCalls += 1;
    final handler = onOpenOutcome;
    if (handler != null) return handler();
    final error = openOutcomeError;
    if (error != null) throw error;
    return openOutcomeResult;
  }

  @override
  Future<List<bridge_chat.ChatSummary>> conversations() async {
    conversationsCalls += 1;
    final current = summaries;
    final error = conversationsError;
    await _gate();
    if (error != null) throw error;
    return current;
  }

  /// Thrown by every `conversation` call while set.
  Object? conversationError;

  /// When set, the next `conversation` call waits on it after its read.
  Completer<void>? conversationGate;

  @override
  Future<bridge_chat.ChatSummary?> conversation(String conversationId) async {
    conversationCalls += 1;
    final error = conversationError;
    if (error != null) throw error;
    final found = [
      for (final row in summaries)
        if (row.id == conversationId) row,
    ];
    final gate = conversationGate;
    conversationGate = null;
    await gate?.future;
    return found.firstOrNull;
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
    final serverResult = serverSummaries;
    final gate = refreshGate;
    if (gate != null) {
      refreshGate = null;
      refreshStarted?.complete();
      await gate.future;
    }
    final error = refreshError;
    if (error != null) throw error;
    if (serverResult != null) {
      summaries = serverResult;
      emitChange('conversations');
    }
  }

  @override
  Future<String> openDirect(String handle) async {
    openedHandle = handle;
    await openDirectGate?.future;
    return openDirectResult;
  }

  @override
  Future<List<bridge_chat.ChatMessageV2>> messages({
    required String conversationId,
    BigInt? before,
    required int limit,
  }) async {
    pages.add((before: before, limit: limit));
    // The engine refuses a page outside 1..=100 (relay-core `messages`,
    // relay-protocol HISTORY_MAX_LIMIT).
    if (limit < 1 || limit > 100) {
      throw const bridge.BridgeError(
        code: 'invalid_input',
        message: 'history limit out of range',
      );
    }
    final error = historyError;
    if (error != null) throw error;
    onMessages?.call(before);
    final page = history
        .where((message) => before == null || message.sequence < before)
        .take(limit)
        .toList();
    // The page is read; a change committed while this waits is not in it.
    final gate = messagesGate;
    if (gate != null) {
      messagesGate = null;
      messagesStarted?.complete();
      await gate.future;
    }
    if (before != null && olderPageGate != null) {
      olderPageStarted?.complete();
      await olderPageGate!.future;
    }
    return page;
  }

  @override
  Future<List<bridge_chat.PendingMessage>> pending(
    String conversationId,
  ) async {
    onPending?.call();
    await _gate();
    return pendingRows;
  }

  Future<void> _gate() async {
    final gate = readGate;
    if (gate == null) return;
    readGate = null;
    readStarted?.complete();
    await gate.future;
  }

  @override
  Future<String> send({
    required String conversationId,
    required String body,
  }) async {
    final error = sendError;
    if (error != null) throw error;
    sent.add((conversationId: conversationId, body: body));
    onSend?.call(conversationId, body);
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
    onRetry?.call(conversationId, clientMessageId);
  }

  /// Mirrors `chat_discard`: only a failed send of that conversation goes,
  /// with a scoped `pending` change; anything else is `invalid_input`.
  @override
  Future<void> discard({
    required String conversationId,
    required String clientMessageId,
  }) async {
    final index = pendingRows.indexWhere(
      (row) =>
          row.clientMessageId == clientMessageId &&
          row.conversationId == conversationId &&
          row.status == 'failed',
    );
    if (index < 0) {
      throw const bridge.BridgeError(
        code: 'invalid_input',
        message: 'only failed sends can be discarded',
      );
    }
    pendingRows = [...pendingRows]..removeAt(index);
    emitChange('pending', conversationId: conversationId);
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

  int reconnectCalls = 0;

  @override
  Future<void> reconnect() async {
    reconnectCalls += 1;
  }

  @override
  Future<String> currentUserId() async {
    lookupCalls += 1;
    return selfUserId;
  }

  @override
  Future<String> lookupUserId(String handle) async {
    lookupCalls += 1;
    final error = lookupError;
    if (error != null) throw error;
    final userId = userIds[handle];
    if (userId == null) {
      throw const bridge.BridgeError(
        code: 'not_found',
        message: 'no account holds this handle',
      );
    }
    return userId;
  }

  /// The engine's cached `/me` handle, and what a refresh of `/v1/me` stores
  /// (emitting `me` when it changed, like the engine).
  String? cachedHandle;
  String refreshedHandle = 'me';
  Object? refreshMeError;
  int refreshMeCalls = 0;
  Completer<void>? handleGate;
  Completer<void>? handleStarted;

  @override
  Future<String?> cachedMyHandle() async {
    cachedHandleCalls += 1;
    final current = cachedHandle;
    final gate = handleGate;
    handleGate = null;
    if (gate != null) {
      handleStarted?.complete();
      await gate.future;
    }
    return current;
  }

  @override
  Future<String> refreshMyHandle() async {
    refreshMeCalls += 1;
    final error = refreshMeError;
    if (error != null) throw error;
    if (cachedHandle != refreshedHandle) {
      cachedHandle = refreshedHandle;
      emitChange('me');
    }
    return refreshedHandle;
  }
}

class _FakeKeyStore implements DatabaseKeyStore {
  final Uint8List key = Uint8List.fromList(
    List<int>.generate(32, (index) => index),
  );

  /// When set, `readOrCreate` stays pending until the test completes it,
  /// so concurrent first calls are genuinely in flight together.
  Completer<void>? gate;

  /// When set, `readOrCreate` fails with this error.
  Object? readError;

  int deleteCalls = 0;

  @override
  Future<Uint8List> readOrCreate() async {
    final pending = gate;
    if (pending != null) await pending.future;
    final error = readError;
    if (error != null) throw error;
    return Uint8List.fromList(key);
  }

  @override
  Future<void> delete() async {
    deleteCalls += 1;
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

  test('maps the deleted peer flag', () async {
    api.summaries = [summary(peerDeleted: true)];
    expect(
      (await repository.watchConversations().first).single.peerDeleted,
      isTrue,
    );
  });

  test('conversation list coalesces changes during its first read', () async {
    api.summaries = [summary(peerHandle: 'old')];
    final gate = api.readGate = Completer<void>();
    api.readStarted = Completer<void>();
    final events = <List<ConversationSummary>>[];
    final sub = repository.watchConversations().listen(events.add);
    await api.readStarted!.future;
    api.summaries = [summary(peerHandle: 'new')];
    for (var i = 0; i < 10; i++) {
      api.emitChange('conversations');
    }
    await pumpEventQueue();
    expect(api.conversationsCalls, 1);
    gate.complete();
    await pumpEventQueue();
    expect(api.conversationsCalls, 2);
    expect(events.map((event) => event.single.peerHandle), ['old', 'new']);
    await sub.cancel();
  });

  test('messages coalesce changes during a read', () async {
    api.history = [confirmed(id: 'old')];
    final gate = api.messagesGate = Completer<void>();
    api.messagesStarted = Completer<void>();
    final events = <List<ChatMessage>>[];
    final sub = repository.watchMessageList('c-1').listen(events.add);
    await api.messagesStarted!.future;
    api.history = [confirmed(id: 'new')];
    for (var i = 0; i < 10; i++) {
      api.emitChange('messages', conversationId: 'c-1');
    }
    await pumpEventQueue();
    expect(api.pages, hasLength(1));
    gate.complete();
    await pumpEventQueue();
    expect(api.pages, hasLength(2));
    expect(events.map((event) => event.single.id), ['old', 'new']);
    await sub.cancel();
  });

  test('saved markers follow message changes and older history', () async {
    api.history = List<bridge_chat.ChatMessageV2>.generate(
      51,
      (i) => confirmed(id: 'm-$i', sequence: 51 - i, saved: i == 50),
    );
    final events = <List<ChatMessage>>[];
    final sub = repository.watchMessageList('c-1').listen(events.add);
    await pumpEventQueue();
    expect(events.last.first.saved, isFalse);
    api.history[0] = confirmed(id: 'm-0', sequence: 51, saved: true);
    api.emitChange('messages', conversationId: 'c-1');
    await pumpEventQueue();
    expect(events.last.first.saved, isTrue);
    api.history[0] = confirmed(id: 'm-0', sequence: 51);
    api.history.insert(0, confirmed(id: 'live', sequence: 52, saved: true));
    api.emitChange('messages', conversationId: 'c-1');
    await pumpEventQueue();
    expect(events.last.first.saved, isTrue);
    expect(events.last[1].saved, isFalse);
    await repository.loadOlder('c-1');
    await pumpEventQueue();
    expect(events.last.last.saved, isTrue);
    await sub.cancel();
  });

  group('saved messages (ADR-080)', () {
    const more = bridge_chat.LoadSavedMessageOutcome.more;
    const loaded = bridge_chat.LoadSavedMessageOutcome.loaded;
    const gone = bridge_chat.LoadSavedMessageOutcome.gone;
    final never = Completer<void>().future;

    /// Every operation, so that they can't differ in what an error means.
    final operations = <String, Future<Object?> Function()>{
      'list': () => repository.savedMessages(),
      'save': () => repository.saveMessage('c-1', 'm-1'),
      'unsave': () async {
        await repository.unsaveMessage('m-1');
        return null;
      },
      'load': () => repository.loadSavedMessage('c-1', 'm-1', never),
      'back to': () => repository.messagesBackTo('c-1', 'm-1'),
    };

    Matcher fails(RelayErrorCode code) => throwsA(
      isA<RelayFailure>().having((error) => error.code, 'code', code),
    );

    test('the list keeps every field, its order and what is missing', () async {
      api.savedPage = const bridge_chat.SavedMessages(
        items: [
          bridge_chat.SavedMessageItem(
            messageId: 'm-2',
            conversationId: 'c-1',
            peerName: 'alice',
            peerDeleted: true,
            senderIsMe: true,
            text: 'Second',
            sentAt: '2026-12-08T10:04:00Z',
            savedAt: '2026-12-09T10:04:00Z',
          ),
          bridge_chat.SavedMessageItem(
            messageId: 'm-1',
            conversationId: 'c-2',
            peerDeleted: false,
            senderIsMe: false,
            text: 'First',
            sentAt: '2026-12-07T10:04:00Z',
            savedAt: '2026-12-08T10:04:00Z',
          ),
        ],
        unavailable: [
          bridge_chat.UnavailableSavedMessage(
            messageId: 'm-3',
            conversationId: 'c-3',
            savedAt: '2026-12-06T10:04:00Z',
          ),
        ],
      );
      final page = await repository.savedMessages(
        conversationId: 'c-1',
        query: 'word',
      );
      expect(api.savedCalls, ['list c-1 word']);
      final [first, second] = page.items;
      expect(first.messageId, 'm-2');
      expect(first.conversationId, 'c-1');
      expect(first.peerName, 'alice');
      expect(first.peerDeleted, isTrue);
      expect(first.senderIsMe, isTrue);
      expect(first.text, 'Second');
      expect(first.sentAt.toUtc(), DateTime.utc(2026, 12, 8, 10, 4));
      expect(first.savedAt.toUtc(), DateTime.utc(2026, 12, 9, 10, 4));
      expect(second.messageId, 'm-1');
      expect(second.peerName, isNull);
      expect(second.peerDeleted, isFalse);
      expect(second.senderIsMe, isFalse);
      final missing = page.unavailable.single;
      expect(missing.messageId, 'm-3');
      expect(missing.conversationId, 'c-3');
      expect(missing.savedAt.toUtc(), DateTime.utc(2026, 12, 6, 10, 4));
    });

    for (final (outcome, result) in [
      (bridge_chat.SaveMessageOutcome.saved, SaveMessageResult.saved),
      (bridge_chat.SaveMessageOutcome.full, SaveMessageResult.full),
      (
        bridge_chat.SaveMessageOutcome.notAvailable,
        SaveMessageResult.notAvailable,
      ),
    ]) {
      test('saving answers ${result.name}', () async {
        api.saveOutcome = outcome;
        expect(await repository.saveMessage('c-1', 'm-1'), result);
        expect(api.savedCalls, ['save c-1 m-1']);
      });
    }

    test('removing asks the engine once', () async {
      await repository.unsaveMessage('m-1');
      expect(api.savedCalls, ['unsave m-1']);
    });

    for (final (last, result) in [
      (loaded, LoadSavedMessageResult.loaded),
      (gone, LoadSavedMessageResult.gone),
    ]) {
      test('loading asks page by page until ${result.name}', () async {
        api.loadOutcomes = [more, more, last];
        expect(await repository.loadSavedMessage('c-1', 'm-1', never), result);
        expect(api.savedCalls, List.filled(3, 'load c-1 m-1'));
      });
    }

    test('a cancelled load asks for no further page', () async {
      api.loadOutcomes = [more, loaded];
      final gate = api.savedGate = Completer<void>();
      final cancelled = Completer<void>();
      final load = expectLater(
        repository.loadSavedMessage('c-1', 'm-1', cancelled.future),
        throwsStateError,
      );
      await pumpEventQueue();
      cancelled.complete();
      await pumpEventQueue();
      gate.complete();
      await load;
      expect(api.savedCalls, ['load c-1 m-1']);
    });

    test('a load cancelled before it starts asks for nothing', () async {
      await expectLater(
        repository.loadSavedMessage('c-1', 'm-1', Future<void>.value()),
        throwsStateError,
      );
      expect(api.savedCalls, isEmpty);
    });

    test('a load stops between two pages when the account changes', () async {
      var current = true;
      repository = BridgeChatRepository(
        api: api,
        keyStore: keyStore,
        dataDirectory: () async => '/tmp/relay-chat-test',
        userId: 'u-1',
        isCurrentAccount: () => current,
      );
      api.loadOutcomes = [more, loaded];
      final gate = api.savedGate = Completer<void>();
      final load = expectLater(
        repository.loadSavedMessage('c-1', 'm-1', never),
        fails(RelayErrorCode.notSignedIn),
      );
      await pumpEventQueue();
      current = false;
      gate.complete();
      await load;
      expect(api.savedCalls, ['load c-1 m-1']);
    });

    test(
      'a chat read back to a message has its marks and what waits',
      () async {
        api
          ..backTo = [
            confirmed(id: 'm-2', sequence: 2),
            confirmed(sequence: 1, saved: true),
          ]
          ..pendingRows = [pendingRow()];
        final window = await repository.messagesBackTo('c-1', 'm-1');
        expect(api.savedCalls, ['back to c-1 m-1']);
        expect(window!.messages.map((message) => message.saved), [
          false,
          false,
          true,
        ]);
        expect(window.messages.first.status, ChatMessageStatus.pending);
        expect(window.historyFailure, isNull);
      },
    );

    test('a message that is not on the phone has no window', () async {
      expect(await repository.messagesBackTo('c-1', 'm-1'), isNull);
    });

    for (final (wire, code) in [
      ('network', RelayErrorCode.network),
      ('not_signed_in', RelayErrorCode.notSignedIn),
      ('invalid_input', RelayErrorCode.invalidInput),
      ('storage', RelayErrorCode.storage),
      ('internal', RelayErrorCode.internal),
    ]) {
      test('$wire reaches the app from every operation', () async {
        api.savedError = bridge.BridgeError(code: wire, message: '');
        for (final MapEntry(key: name, value: run) in operations.entries) {
          await expectLater(run(), fails(code), reason: name);
        }
      });
    }

    test('an unknown error is internal in every operation', () async {
      api.savedError = StateError('broken');
      for (final MapEntry(key: name, value: run) in operations.entries) {
        await expectLater(run(), fails(RelayErrorCode.internal), reason: name);
      }
    });

    test('messages, the chat list and a resync announce a change', () async {
      var changes = 0;
      final sub = repository.watchChanges().listen((_) => changes += 1);
      await pumpEventQueue();
      api
        ..emitChange('messages', conversationId: 'c-1')
        ..emitChange('messages', conversationId: 'c-2')
        ..emitChange('conversations')
        ..emitChange('resync_all');
      await pumpEventQueue();
      expect(changes, 4);
      api
        ..emitChange('pending', conversationId: 'c-1')
        ..emitChange('me');
      await pumpEventQueue();
      expect(changes, 4);
      expect(api.savedCalls, isEmpty, reason: 'a notice loads nothing');
      await sub.cancel();
    });

    test('the change notices end with the account', () async {
      var done = false;
      final sub = repository.watchChanges().listen(
        (_) {},
        onDone: () => done = true,
      );
      await pumpEventQueue();
      repository.endAccount();
      await pumpEventQueue();
      expect(done, isTrue);
      expect(api.isFollowed, isFalse);
      await sub.cancel();
    });
  });

  test(
    'coalesced message reload retains the preceding window on error',
    () async {
      api.history = [confirmed(id: 'old')];
      final gate = api.messagesGate = Completer<void>();
      api.messagesStarted = Completer<void>();
      final events = <MessageWindow>[];
      final sub = repository.watchMessages('c-1').listen(events.add);
      await api.messagesStarted!.future;
      api.historyError = const bridge.BridgeError(
        code: 'network',
        message: 'offline',
      );
      for (var i = 0; i < 10; i++) {
        api.emitChange('messages', conversationId: 'c-1');
      }
      await pumpEventQueue();
      gate.complete();
      await pumpEventQueue();
      expect(api.pages, hasLength(2));
      expect(events, hasLength(2));
      expect(events.last.messages.single.id, 'old');
      expect(events.last.historyFailure?.code, RelayErrorCode.network);
      await sub.cancel();
    },
  );

  test('own handle coalesces changes during a read', () async {
    api.cachedHandle = api.refreshedHandle = 'old';
    final gate = api.handleGate = Completer<void>();
    api.handleStarted = Completer<void>();
    final events = <String?>[];
    final sub = repository.watchMyHandle().listen(events.add);
    await api.handleStarted!.future;
    api.cachedHandle = api.refreshedHandle = 'new';
    for (var i = 0; i < 10; i++) {
      api.emitChange('me');
    }
    await pumpEventQueue();
    expect(api.cachedHandleCalls, 1);
    gate.complete();
    await pumpEventQueue();
    expect(api.cachedHandleCalls, 2);
    expect(events, ['old', 'new']);
    await sub.cancel();
  });

  test('a change while the next read waits is included in that read', () async {
    api.summaries = [summary(peerHandle: 'old')];
    final gate = api.readGate = Completer<void>();
    api.readStarted = Completer<void>();
    final firstDelivered = Completer<void>();
    final events = <List<ConversationSummary>>[];
    late final StreamSubscription<List<ConversationSummary>> sub;
    sub = repository.watchConversations().listen((event) {
      events.add(event);
      if (events.length == 1) {
        sub.pause();
        firstDelivered.complete();
      }
    });
    await api.readStarted!.future;
    api.emitChange('conversations');
    await pumpEventQueue();
    gate.complete();
    await firstDelivered.future;
    api.summaries = [summary(peerHandle: 'last')];
    api.emitChange('conversations');
    await pumpEventQueue();
    expect(api.conversationsCalls, 1);
    sub.resume();
    await pumpEventQueue();
    expect(api.conversationsCalls, 2);
    expect(events.last.single.peerHandle, 'last');
    await sub.cancel();
  });

  test(
    'a failed queued read reports an error and the next read runs',
    () async {
      final events = <List<ConversationSummary>>[];
      final errors = <Object>[];
      final sub = repository.watchConversations().listen(
        events.add,
        onError: errors.add,
      );
      await pumpEventQueue();
      final gate = api.readGate = Completer<void>();
      api.readStarted = Completer<void>();
      api.conversationsError = const bridge.BridgeError(
        code: 'network',
        message: 'offline',
      );
      api.emitChange('conversations');
      await api.readStarted!.future;
      api.conversationsError = null;
      api.summaries = [summary(peerHandle: 'recovered')];
      api.emitChange('conversations');
      await pumpEventQueue();
      gate.complete();
      await pumpEventQueue();
      expect(errors, hasLength(1));
      expect(api.conversationsCalls, 3);
      expect(events.last.single.peerHandle, 'recovered');
      await sub.cancel();
    },
  );

  test(
    'cancelling during a read discards the waiting read and late error',
    () async {
      final gate = api.readGate = Completer<void>();
      api.readStarted = Completer<void>();
      api.conversationsError = const bridge.BridgeError(
        code: 'network',
        message: 'offline',
      );
      final events = <List<ConversationSummary>>[];
      final errors = <Object>[];
      final sub = repository.watchConversations().listen(
        events.add,
        onError: errors.add,
      );
      await api.readStarted!.future;
      api.emitChange('conversations');
      await pumpEventQueue();
      final cancelled = sub.cancel();
      gate.complete();
      await cancelled;
      await pumpEventQueue();
      expect(api.conversationsCalls, 1);
      expect(events, isEmpty);
      expect(errors, isEmpty);
    },
  );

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

    final messages = await repository.watchMessageList('c-1').first;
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

  test(
    'maps confirmed outgoing receipt statuses and ignores unknown claims',
    () async {
      api.history = [
        confirmed(id: '1', status: 'read'),
        confirmed(id: '2', status: 'delivered'),
        confirmed(id: '3', status: 'future'),
        confirmed(id: '4', mine: false, status: 'read'),
      ];
      final events = <List<ChatMessage>>[];
      final subscription = repository
          .watchMessageList('c-1')
          .listen(events.add);
      await pumpEventQueue();
      expect(events.last.map((m) => m.status), [
        ChatMessageStatus.read,
        ChatMessageStatus.delivered,
        ChatMessageStatus.sent,
        ChatMessageStatus.sent,
      ]);
      await subscription.cancel();
    },
  );

  test('receipt arriving during a page read refreshes the status', () async {
    api.history = [confirmed(status: 'sent')];
    final gate = api.messagesGate = Completer<void>();
    api.messagesStarted = Completer<void>();
    final events = <List<ChatMessage>>[];
    final subscription = repository.watchMessageList('c-1').listen(events.add);
    await api.messagesStarted!.future;
    api.history = [confirmed(status: 'read')];
    api.emitChange('messages', conversationId: 'c-1');
    gate.complete();
    await pumpEventQueue();
    expect(events.last.single.status, ChatMessageStatus.read);
    await subscription.cancel();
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

    final messages = await repository.watchMessageList('c-1').first;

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
    'a failed database key read is a storage error and retries cleanly',
    () async {
      keyStore.readError = PlatformException(code: 'storage_unreadable');

      await expectLater(
        repository.watchConversations().first,
        throwsA(
          isA<RelayFailure>().having(
            (failure) => failure.code,
            'code',
            RelayErrorCode.storage,
          ),
        ),
      );
      expect(api.configureCalls, 0);
      expect(keyStore.deleteCalls, 0);

      keyStore.readError = null;
      api.summaries = [summary()];

      expect(await repository.watchConversations().first, hasLength(1));
      expect(api.configureCalls, 1);
      expect(keyStore.deleteCalls, 0);
    },
  );

  test('refreshes conversations without duplicating concurrent calls and re-emits on each change kind (F9)', () async {
    api.summaries = [summary()];
    api.refreshError = const bridge.BridgeError(
      code: 'network',
      message: 'offline',
    );
    final gate = api.refreshGate = Completer<void>();
    api.refreshStarted = Completer<void>();

    final events = <List<ConversationSummary>>[];
    final subscription = repository.watchConversations().listen(events.add);
    await api.refreshStarted!.future;
    expect(events, hasLength(1));
    expect(api.refreshCalls, 1);

    // Concurrent watchers share the in-flight refresh.
    final concurrent = repository.watchConversations().listen((_) {});
    await pumpEventQueue();
    expect(api.refreshCalls, 1);

    gate.complete();
    await pumpEventQueue();

    // The list previews pending and failed sends (ADR-032 §3).
    api.emitChange('pending', conversationId: 'c-1');
    await pumpEventQueue();
    expect(events, hasLength(2));

    api.emitChange('conversations');
    await pumpEventQueue();
    expect(events, hasLength(3));
    // ConversationsChanged itself does not trigger another refresh (avoids
    // echoing refresh_conversations' own ConversationsChanged event).
    expect(api.refreshCalls, 1);

    api.emitChange('messages', conversationId: 'c-1');
    await pumpEventQueue();
    expect(events, hasLength(4));

    api.emitChange('resync_all');
    await pumpEventQueue();
    expect(events, hasLength(5));
    expect(api.refreshCalls, 2);

    // Unknown kinds, such as `me`, leave the list alone.
    api.emitChange('me');
    await pumpEventQueue();
    expect(events, hasLength(5));

    // A later watch after completion/failure reaches the bridge again.
    final second = repository.watchConversations().listen((_) {});
    await pumpEventQueue();
    expect(api.refreshCalls, 3);

    await subscription.cancel();
    await concurrent.cancel();
    await second.cancel();
  });

  test(
    'a second refresh after a change or re-login reaches the bridge (F9)',
    () async {
      api.summaries = [summary(id: 'c-1', peerHandle: 'alice')];

      final first = <List<ConversationSummary>>[];
      final firstSub = repository.watchConversations().listen(first.add);
      await pumpEventQueue();
      expect(api.refreshCalls, 1);
      expect(first.single.map((c) => c.peerHandle), ['alice']);

      // The next refresh must bring the server's new conversation into cache.
      api.serverSummaries = [
        summary(id: 'c-2', peerHandle: 'bob'),
        summary(id: 'c-1', peerHandle: 'alice'),
      ];
      await firstSub.cancel();

      final second = <List<ConversationSummary>>[];
      final secondSub = repository.watchConversations().listen(second.add);
      await pumpEventQueue();
      expect(api.refreshCalls, 2);
      expect(second.first.map((c) => c.peerHandle), ['alice']);
      expect(second.last.map((c) => c.peerHandle), ['bob', 'alice']);

      await secondSub.cancel();
    },
  );

  test(
    'resync during refresh runs one follow-up with the newer server data',
    () async {
      api.summaries = [summary(peerHandle: 'alice')];
      api.serverSummaries = [summary(peerHandle: 'alice')];
      final gate = api.refreshGate = Completer<void>();
      api.refreshStarted = Completer<void>();
      final events = <List<ConversationSummary>>[];
      final subscription = repository.watchConversations().listen(events.add);
      await api.refreshStarted!.future;
      final concurrent = repository.watchConversations().listen((_) {});
      await pumpEventQueue();

      api.emitChange('resync_all');
      api.emitChange('resync_all');
      await pumpEventQueue();
      api.serverSummaries = [summary(peerHandle: 'bob')];
      expect(api.refreshCalls, 1);
      gate.complete();
      await pumpEventQueue();

      expect(api.refreshCalls, 2);
      expect(events.last.single.peerHandle, 'bob');
      await subscription.cancel();
      await concurrent.cancel();
    },
  );

  test('a new session during refresh gets a follow-up', () async {
    api.summaries = [summary(peerHandle: 'alice')];
    api.serverSummaries = [summary(peerHandle: 'alice')];
    final gate = api.refreshGate = Completer<void>();
    api.refreshStarted = Completer<void>();
    final first = repository.watchConversations().listen((_) {});
    await api.refreshStarted!.future;
    await first.cancel();
    api.serverSummaries = [summary(peerHandle: 'bob')];
    final events = <List<ConversationSummary>>[];
    final second = repository.watchConversations().listen(events.add);
    await pumpEventQueue();
    expect(api.refreshCalls, 1);
    gate.complete();
    await pumpEventQueue();
    expect(api.refreshCalls, 2);
    expect(events.last.single.peerHandle, 'bob');
    await second.cancel();
  });

  test(
    're-emits messages only for its own conversation and pending changes',
    () async {
      api.history = [confirmed()];
      api.pendingRows = [pendingRow()];

      final events = <List<ChatMessage>>[];
      final subscription = repository
          .watchMessageList('c-1')
          .listen(events.add);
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

      // A pending change without a conversation means any of them.
      api.emitChange('pending');
      await pumpEventQueue();
      expect(events, hasLength(5));

      await subscription.cancel();
    },
  );

  test('loadOlder pages before the oldest sequence and grows the window', () async {
    api.history = List<bridge_chat.ChatMessageV2>.generate(
      60,
      (index) => confirmed(id: 'm-${60 - index}', sequence: 60 - index),
    );

    final events = <List<ChatMessage>>[];
    final subscription = repository.watchMessageList('c-1').listen(events.add);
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

    // Repeated top-of-history requests do not cross the bridge once exhausted.
    final pages = api.pages.length;
    for (var scroll = 0; scroll < 5; scroll++) {
      await repository.loadOlder('c-1');
    }
    expect(api.pages.length, pages);

    await pumpEventQueue();
    expect(events, hasLength(2));
    expect(events.last, hasLength(60));

    await subscription.cancel();
  });

  test(
    'opened history pages past its cursor and stops at the real start',
    () async {
      api.history = List<bridge_chat.ChatMessageV2>.generate(
        300,
        (index) => confirmed(id: 'm-${300 - index}', sequence: 300 - index),
      );
      final events = <List<ChatMessage>>[];
      final subscription = repository
          .watchMessageList('c-1')
          .listen(events.add);
      await pumpEventQueue();

      await repository.loadOlder('c-1', beforeSequence: 130);
      await pumpEventQueue();
      expect(
        events.last.map((message) => message.sequence),
        List.generate(250, (index) => 300 - index),
      );

      await repository.loadOlder('c-1', beforeSequence: 51);
      await pumpEventQueue();
      expect(events.last.last.sequence, 1);
      await repository.loadOlder('c-1', beforeSequence: 1);
      final pages = api.pages.length;
      await repository.loadOlder('c-1', beforeSequence: 1);
      expect(api.pages.length, pages);
      await subscription.cancel();
    },
  );

  test('a failed catch-up can be retried without losing the cursor', () async {
    api.history = List<bridge_chat.ChatMessageV2>.generate(
      300,
      (index) => confirmed(id: 'm-${300 - index}', sequence: 300 - index),
    );
    final events = <List<ChatMessage>>[];
    final subscription = repository.watchMessageList('c-1').listen(events.add);
    await pumpEventQueue();
    api.onMessages = (before) {
      if (before == BigInt.from(201)) {
        throw const bridge.BridgeError(code: 'network', message: 'offline');
      }
    };
    await expectLater(
      repository.loadOlder('c-1', beforeSequence: 130),
      throwsA(isA<RelayFailure>()),
    );
    expect(events.last.last.sequence, 251);
    api.onMessages = null;
    await repository.loadOlder('c-1', beforeSequence: 130);
    await pumpEventQueue();
    expect(events.last.last.sequence, 51);
    await subscription.cancel();
  });

  testWidgets('scrolling at exhausted history makes no more bridge loads', (
    tester,
  ) async {
    api.history = List<bridge_chat.ChatMessageV2>.generate(
      60,
      (index) => confirmed(id: 'm-${60 - index}', sequence: 60 - index),
    );
    await tester.pumpWidget(
      relayTestApp(
        const ConversationScreen(conversationId: 'c-1'),
        overrides: [
          chatRepositoryProvider.overrideWithValue(repository),
          savedMessagesRepositoryProvider.overrideWithValue(
            FakeSavedMessagesRepository(),
          ),
        ],
      ),
    );
    await tester.pumpAndSettle();
    final scroll = tester.widget<ListView>(find.byType(ListView)).controller!;
    scroll.jumpTo(scroll.position.maxScrollExtent);
    await tester.pumpAndSettle();
    final pages = api.pages.length;
    for (var attempt = 0; attempt < 5; attempt++) {
      scroll.jumpTo(scroll.position.maxScrollExtent - 20);
      await tester.pumpAndSettle();
      scroll.jumpTo(scroll.position.maxScrollExtent);
      await tester.pumpAndSettle();
    }
    expect(api.pages.length, pages);
    await tester.pumpWidget(const SizedBox.shrink());
  });

  test('an empty history page stays exhausted until messages change', () async {
    api.history = List<bridge_chat.ChatMessageV2>.generate(
      50,
      (index) => confirmed(id: 'm-${50 - index}', sequence: 50 - index),
    );
    final subscription = repository.watchMessageList('c-1').listen((_) {});
    await pumpEventQueue();
    await repository.loadOlder('c-1');
    final pages = api.pages.length;
    await repository.loadOlder('c-1');
    await repository.loadOlder('c-1');
    expect(api.pages.length, pages);
    api.emitChange('messages', conversationId: 'c-1');
    await pumpEventQueue();
    final reloaded = api.pages.length;
    await repository.loadOlder('c-1');
    expect(api.pages.length, greaterThan(reloaded));
    await subscription.cancel();
  });

  test('loadOlder does nothing before any message is confirmed', () async {
    api.pendingRows = [pendingRow()];

    final events = <List<ChatMessage>>[];
    final subscription = repository.watchMessageList('c-1').listen(events.add);
    await pumpEventQueue();
    expect(events.single, hasLength(1));

    await repository.loadOlder('c-1');
    await pumpEventQueue();

    // Only the window read: nothing older was requested.
    expect(events, hasLength(1));
    expect(api.pages, hasLength(2));

    await subscription.cancel();
  });

  test(
    'message arrival during loadOlder does not cache stale exhaustion',
    () async {
      api.history = List<bridge_chat.ChatMessageV2>.generate(
        60,
        (index) => confirmed(id: 'm-${60 - index}', sequence: 60 - index),
      );
      final events = <List<ChatMessage>>[];
      final subscription = repository
          .watchMessageList('c-1')
          .listen(events.add);
      await pumpEventQueue();
      api.olderPageGate = Completer<void>();
      api.olderPageStarted = Completer<void>();
      final loading = repository.loadOlder('c-1');
      await api.olderPageStarted!.future;
      api.history.insert(0, confirmed(id: 'm-61', sequence: 61));
      api.emitChange('messages', conversationId: 'c-1');
      await pumpEventQueue();
      api.olderPageGate!.complete();
      await loading;
      await pumpEventQueue();
      expect(events.last.last.sequence, 2);
      api.olderPageGate = null;
      await repository.loadOlder('c-1');
      await pumpEventQueue();
      expect(events.last, hasLength(61));
      expect(events.last.last.sequence, 1);
      await subscription.cancel();
    },
  );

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

    // A resync only a server update can finish is not "updating" (ADR-029).
    api.emitState('reset_required');
    await pumpEventQueue();
    expect(phases.last, ConnectionPhase.serverUpdateNeeded);

    api.emitState('signed_out');
    await pumpEventQueue();
    expect(phases.last, ConnectionPhase.offline);

    api.emitState('update_required');
    await pumpEventQueue();
    expect(phases.last, ConnectionPhase.updateRequired);

    await subscription.cancel();
  });

  // ADR-040: close 4012 is its own phase, never `offline` or a sign-out, and
  // only the explicit reconnect asks the engine to restart.
  test(
    'watchConnection maps replaced and reconnect restarts the engine',
    () async {
      final phases = <ConnectionPhase>[];
      final subscription = repository.watchConnection().listen(phases.add);
      await pumpEventQueue();

      api.emitState('replaced');
      await pumpEventQueue();
      expect(phases, [ConnectionPhase.replaced]);
      expect(api.reconnectCalls, 0);

      await repository.reconnect();
      expect(api.reconnectCalls, 1);

      await subscription.cancel();
    },
  );

  // ADR-042: `connection_failed` is its own phase, never `offline` or a
  // sign-out, and only the explicit retry asks the engine to restart.
  test(
    'watchConnection maps connection_failed and reconnect retries',
    () async {
      final phases = <ConnectionPhase>[];
      final subscription = repository.watchConnection().listen(phases.add);
      await pumpEventQueue();

      api.emitState('connection_failed');
      await pumpEventQueue();
      expect(phases, [ConnectionPhase.connectionFailed]);
      expect(api.reconnectCalls, 0);

      await repository.reconnect();
      expect(api.reconnectCalls, 1);

      await subscription.cancel();
    },
  );

  test('isSelf compares the handle owner with the signed-in account', () async {
    expect(await repository.isSelf('me'), isTrue);
    expect(await repository.isSelf('alice'), isFalse);
    expect(await repository.isSelf('newcomer'), isFalse);
  });

  // Ported from the deleted settings lookup (design/12 §6): a lookup bridge
  // error other than not_found maps to its RelayFailure.
  test('isSelf maps any other lookup bridge error to RelayFailure', () async {
    api.lookupError = const bridge.BridgeError(
      code: 'network',
      message: 'connection refused',
    );

    await expectLater(
      repository.isSelf('alice'),
      throwsA(
        isA<RelayFailure>().having(
          (f) => f.code,
          'code',
          RelayErrorCode.network,
        ),
      ),
    );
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

  test('CI-82 only a real UTC time is the start of a chat', () async {
    for (final (sent, expected) in [
      (null, null),
      ('', null),
      ('garbage', null),
      ('2026-05-03', null),
      ('2026-05-03T08:00:00', null),
      (
        '2026-05-03T23:30:00.123456789Z',
        DateTime.utc(2026, 5, 3, 23, 30, 0, 123, 456),
      ),
      ('2026-05-03T23:30:00Z', DateTime.utc(2026, 5, 3, 23, 30)),
    ]) {
      api.summaries = [summary(createdAt: sent)];
      final listed = await repository.watchConversations().first;
      expect(listed.single.startedAt, expected, reason: '$sent');
      final single = await repository.conversation('c-1');
      expect(single!.startedAt, expected, reason: '$sent');
      expect(single.lastActivityAt, DateTime.utc(2026, 12, 8, 10, 5).toLocal());
    }
  });

  test('CI-86 a chat just opened has its stored start or none', () async {
    api.summaries = [summary(createdAt: '2026-05-03T08:00:00Z')];
    final stored = await repository.openDirect('alice');
    expect(stored.startedAt, DateTime.utc(2026, 5, 3, 8));

    api.openDirectResult = 'c-9';
    final unknown = await repository.openDirect('bob');
    expect(unknown.id, 'c-9');
    expect(unknown.startedAt, isNull);
  });

  group('watchConversation', () {
    late List<Object?> events;
    late StreamSubscription<ConversationSummary?> subscription;

    /// The start of the chat in each answer, or what was sent instead.
    void watch() {
      events = [];
      subscription = repository
          .watchConversation('c-1')
          .listen(
            (chat) => events.add(chat == null ? 'no chat' : chat.startedAt),
            onError: events.add,
          );
      addTearDown(subscription.cancel);
    }

    void store(String? createdAt) {
      api.summaries = [summary(createdAt: createdAt)];
      api.emitChange('conversations');
    }

    final start = DateTime.utc(2026, 5, 3, 8);
    const sent = '2026-05-03T08:00:00Z';

    test('CI-85 follows the stored chat and asks the server nothing', () async {
      api.serverSummaries = [summary(peerHandle: 'from the server')];
      watch();
      await pumpEventQueue();
      expect(events, ['no chat']);
      store(null);
      await pumpEventQueue();
      store(sent);
      await pumpEventQueue();
      api.summaries = [];
      api.emitChange('resync_all');
      await pumpEventQueue();

      expect(events, ['no chat', null, start, 'no chat']);
      expect(api.conversationCalls, 4);
      expect((api.refreshCalls, api.lookupCalls), (0, 0));
      expect(api.pages, isEmpty);
      expect(api.markedRead, isEmpty);
    });

    test('messages and pending sends alone cause no read', () async {
      store(sent);
      watch();
      await pumpEventQueue();
      api
        ..emitChange('messages', conversationId: 'c-1')
        ..emitChange('pending', conversationId: 'c-1')
        ..emitChange('pending')
        ..emitChange('me');
      await pumpEventQueue();
      expect(events, [start]);
      expect(api.conversationCalls, 1);
    });

    test('a change during the first read is not missed', () async {
      api.summaries = [summary()];
      final gate = api.conversationGate = Completer<void>();
      watch();
      await pumpEventQueue();
      expect(api.conversationCalls, 1);
      store(sent);
      await pumpEventQueue();
      gate.complete();
      await pumpEventQueue();
      expect(events, [null, start]);
    });

    const failed = bridge.BridgeError(code: 'storage', message: '');

    test('a first read that fails is an error', () async {
      api.conversationError = failed;
      watch();
      await pumpEventQueue();
      expect(events, [
        isA<RelayFailure>().having(
          (failure) => failure.code,
          'code',
          RelayErrorCode.storage,
        ),
      ]);
    });

    test(
      'a later read that fails changes nothing, the next one does',
      () async {
        store(null);
        watch();
        await pumpEventQueue();
        api.conversationError = failed;
        store(sent);
        await pumpEventQueue();
        expect(events, [null]);
        expect(api.conversationCalls, 2);

        api.conversationError = null;
        api.emitChange('conversations');
        await pumpEventQueue();
        expect(events, [null, start]);
      },
    );

    /// Five changes in a row; the last one leaves [start] in the store.
    Future<void> burst() async {
      for (var day = 7; day >= 3; day -= 1) {
        store('2026-05-0${day}T08:00:00Z');
        await pumpEventQueue();
      }
    }

    /// A watcher whose read is under way, the first one or one after a change.
    Future<Completer<void>> blockedRead({required bool first}) async {
      api.summaries = [summary()];
      if (!first) {
        watch();
        await pumpEventQueue();
        expect(events, [null]);
        api.conversationCalls = 0;
      }
      final gate = api.conversationGate = Completer<void>();
      first ? watch() : api.emitChange('conversations');
      await pumpEventQueue();
      expect(api.conversationCalls, 1);
      events.clear();
      return gate;
    }

    for (final first in [true, false]) {
      final read = first ? 'the first read' : 'a later read';

      test(
        'a burst during $read is one more read, of the last state',
        () async {
          final gate = await blockedRead(first: first);
          await burst();
          expect(api.conversationCalls, 1);
          gate.complete();
          await pumpEventQueue();
          expect(events, [null, start]);
          expect(api.conversationCalls, 2);

          // The next burst starts over.
          final next = api.conversationGate = Completer<void>();
          await burst();
          expect(api.conversationCalls, 3);
          next.complete();
          await pumpEventQueue();
          expect(events.last, start);
          expect(api.conversationCalls, 4);
        },
      );

      test('nothing follows when $read outlives its listener', () async {
        final gate = await blockedRead(first: first);
        await burst();
        unawaited(subscription.cancel());
        await burst();
        gate.complete();
        await pumpEventQueue();
        expect(events, isEmpty);
        expect(api.conversationCalls, 1);
        expect(api.isFollowed, isFalse);
      });

      test('nothing follows when $read outlives its account', () async {
        final gate = await blockedRead(first: first);
        await burst();
        repository.endAccount();
        await burst();
        gate.complete();
        await pumpEventQueue();
        expect(events, isEmpty);
        expect(api.conversationCalls, 1);
        expect(api.isFollowed, isFalse);
      });
    }

    final isStorageFailure = isA<RelayFailure>().having(
      (failure) => failure.code,
      'code',
      RelayErrorCode.storage,
    );

    test('a first read that fails behind a burst is an error, then the last '
        'state', () async {
      final gate = await blockedRead(first: true);
      await burst();
      gate.completeError(failed);
      await pumpEventQueue();
      expect(events, [isStorageFailure, start]);
      expect(api.conversationCalls, 2);

      // From here on it follows like any other.
      store(null);
      await pumpEventQueue();
      expect(events, [isStorageFailure, start, null]);
    });

    test('a first read that fails with nothing waiting is the end', () async {
      final gate = await blockedRead(first: true);
      var done = false;
      subscription.onDone(() => done = true);
      gate.completeError(failed);
      await pumpEventQueue();
      expect(events, [isStorageFailure]);
      expect(done, isTrue);
      expect(api.isFollowed, isFalse);
      store(sent);
      await pumpEventQueue();
      expect(events, hasLength(1));
      expect(api.conversationCalls, 1);
    });

    for (final accountEnds in [false, true]) {
      final end = accountEnds ? 'account' : 'listener';
      test(
        'nothing follows a failed first read once its $end is gone',
        () async {
          final gate = await blockedRead(first: true);
          await burst();
          final next = api.conversationGate = Completer<void>();
          gate.completeError(failed);
          await pumpEventQueue();
          expect(events, [isStorageFailure]);
          expect(api.conversationCalls, 2);

          accountEnds
              ? repository.endAccount()
              : unawaited(subscription.cancel());
          await burst();
          next.complete();
          await pumpEventQueue();
          expect(events, hasLength(1));
          expect(api.conversationCalls, 2);
          expect(api.isFollowed, isFalse);
        },
      );
    }

    // A cancelled stream hands its last error to whoever cancelled it. Nobody
    // looks there, so it would end up as an unhandled error.
    for (final changes in [false, true]) {
      final behind = changes ? ' behind a burst' : '';
      test(
        'a first read that fails$behind after its listener left is nobody\'s '
        'error',
        () async {
          final gate = await blockedRead(first: true);
          if (changes) await burst();
          final left = subscription.cancel();
          gate.completeError(failed);
          await expectLater(left, completes);
          expect(events, isEmpty);
          expect(api.conversationCalls, 1);
          expect(api.isFollowed, isFalse);
        },
      );
    }

    test('no other watcher fails once its listener left', () async {
      final events = <Object?>[];
      for (final open in <Stream<Object?> Function()>[
        repository.watchConversations,
        () => repository.watchMessages('c-1'),
        repository.watchMyHandle,
      ]) {
        final gate = api.configureGate = Completer<void>();
        final left = open().listen(events.add, onError: events.add);
        await pumpEventQueue();
        final cancelled = left.cancel();
        gate.completeError(failed);
        await expectLater(cancelled, completes);
        expect(events, isEmpty);
      }
    });

    test('a later read that fails behind a burst leaves one more', () async {
      final gate = await blockedRead(first: false);
      await burst();
      gate.completeError(failed);
      await pumpEventQueue();
      expect(events, [start]);
      expect(api.conversationCalls, 2);
    });
  });

  test('markRead passes the sequence to the bridge as is', () async {
    await repository.markRead('c-1', 7);

    expect(api.markedRead.single.conversationId, 'c-1');
    expect(api.markedRead.single.upToSequence, BigInt.from(7));
  });

  test('pending RFC3339 millisecond timestamps parse exactly', () async {
    api.pendingRows = [pendingRow(createdAt: '2026-12-09T10:00:04.987Z')];

    final messages = await repository.watchMessageList('c-1').first;

    expect(
      messages.single.sentAt,
      DateTime.utc(2026, 12, 9, 10, 0, 4, 987).toLocal(),
    );
    expect(messages.single.sentAt.isUtc, isFalse);
  });

  group('pending changes alone update the preview and the open timeline', () {
    late List<List<ConversationSummary>> lists;
    late List<List<ChatMessage>> timelines;
    late StreamSubscription<List<ConversationSummary>> listSubscription;
    late StreamSubscription<List<ChatMessage>> timelineSubscription;

    /// Puts the engine's view of one own send in place: its row and the
    /// summary that previews it.
    void engineHolds(String state) {
      api.pendingRows = [pendingRow(body: 'hi', status: state)];
      api.summaries = [summary(preview: 'hi', kind: 'self', state: state)];
    }

    setUp(() async {
      api.summaries = [summary()];
      lists = [];
      timelines = [];
      listSubscription = repository.watchConversations().listen(lists.add);
      timelineSubscription = repository
          .watchMessageList('c-1')
          .listen(timelines.add);
      await pumpEventQueue();
      expect((lists.length, timelines.length), (1, 1));
    });

    tearDown(() async {
      await listSubscription.cancel();
      await timelineSubscription.cancel();
    });

    test('an offline enqueue', () async {
      api.onSend = (conversationId, body) {
        engineHolds('pending');
        api.emitChange('pending', conversationId: conversationId);
      };

      await repository.send('c-1', 'hi');
      await pumpEventQueue();

      expect((lists.length, timelines.length), (2, 2));
      expect(lists.last.single.lastMessagePreview, 'hi');
      expect(lists.last.single.previewState, PreviewState.pending);
      expect(timelines.last.single.status, ChatMessageStatus.pending);
    });

    test('a failure', () async {
      engineHolds('failed');
      api.emitChange('pending', conversationId: 'c-1');
      await pumpEventQueue();

      expect((lists.length, timelines.length), (2, 2));
      expect(lists.last.single.previewState, PreviewState.failed);
      expect(timelines.last.single.status, ChatMessageStatus.failed);
    });

    test('a retry', () async {
      api.onRetry = (conversationId, clientMessageId) {
        engineHolds('pending');
        api.emitChange('pending', conversationId: conversationId);
      };

      await repository.retry('c-1', 'p-1');
      await pumpEventQueue();

      expect((lists.length, timelines.length), (2, 2));
      expect(lists.last.single.previewState, PreviewState.pending);
      expect(timelines.last.single.status, ChatMessageStatus.pending);
    });
  });

  test('the list shows a draft after leaving and never reads because of a save '
      'while typing', () async {
    final lists = <List<ConversationSummary>>[];
    final listening = repository.watchConversations().listen(lists.add);
    await pumpEventQueue();
    final before = lists.length;
    api.onSaveDraft = (text, {required leaving}) {
      api.summaries = [summary(preview: 'hi', draft: text)];
      if (leaving) api.emitChange('conversations');
    };
    Future<void> save(String text, {bool leaving = false}) => repository
        .saveDraft('c-1', ticket: BigInt.one, text: text, leaving: leaving);

    for (var second = 0; second < 10; second += 1) {
      await save('text $second');
      await pumpEventQueue();
    }
    expect(lists, hasLength(before));

    await save('the last text', leaving: true);
    await pumpEventQueue();
    expect(lists, hasLength(before + 1));
    final chat = lists.last.single;
    expect(chat.draftPreview, 'the last text');
    expect(chat.lastMessagePreview, 'hi');
    expect('$chat', isNot(contains('the last text')));
    await listening.cancel();
  });

  test('discard removes a failed send and rejects the rest', () async {
    api.history = [confirmed(id: 'm-1')];
    api.pendingRows = [
      pendingRow(clientMessageId: 'p-queued'),
      pendingRow(clientMessageId: 'p-failed', status: 'failed'),
    ];
    final timelines = <List<ChatMessage>>[];
    final subscription = repository
        .watchMessageList('c-1')
        .listen(timelines.add);
    await pumpEventQueue();
    expect(timelines.single, hasLength(3));

    for (final id in ['p-queued', 'm-1']) {
      await expectLater(
        repository.discard('c-1', id),
        throwsA(
          isA<RelayFailure>().having(
            (failure) => failure.code,
            'code',
            RelayErrorCode.invalidInput,
          ),
        ),
      );
    }
    await pumpEventQueue();
    expect(timelines, hasLength(1));

    await repository.discard('c-1', 'p-failed');
    await pumpEventQueue();

    expect(timelines, hasLength(2));
    expect(timelines.last.map((message) => message.clientMessageId), [
      'p-queued',
      'm-1',
    ]);
    await subscription.cancel();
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

  test('lookup tells found, self and not found apart', () async {
    expect(await repository.lookup('alice'), isA<UserFound>());
    expect((await repository.lookup('alice') as UserFound).handle, 'alice');
    expect(await repository.lookup('me'), isA<UserIsSelf>());
    expect(await repository.lookup('newcomer'), isA<UserNotFound>());
  });

  test('lookup maps any other bridge error to RelayFailure', () async {
    api.lookupError = const bridge.BridgeError(
      code: 'network',
      message: 'connection refused',
    );

    await expectLater(
      repository.lookup('alice'),
      throwsA(
        isA<RelayFailure>().having(
          (f) => f.code,
          'code',
          RelayErrorCode.network,
        ),
      ),
    );
  });

  test('watchMyHandle emits the cache, then the refreshed handle', () async {
    api
      ..cachedHandle = null
      ..refreshedHandle = 'asha';
    final handles = <String?>[];
    final subscription = repository.watchMyHandle().listen(handles.add);
    await pumpEventQueue();

    expect(api.refreshMeCalls, 1);
    expect(handles, [null, 'asha']);

    // A later `me` change re-reads the cache.
    api.cachedHandle = 'asha_2';
    api.emitChange('me');
    await pumpEventQueue();
    expect(handles.last, 'asha_2');

    // Other changes don't touch the handle.
    api.emitChange('messages', conversationId: 'c-1');
    await pumpEventQueue();
    expect(handles, hasLength(3));
    await subscription.cancel();
  });

  test('watchMyHandle keeps the cached handle when refresh fails', () async {
    api
      ..cachedHandle = 'asha'
      ..refreshMeError = const bridge.BridgeError(
        code: 'network',
        message: 'offline',
      );
    final handles = <String?>[];
    final errors = <Object>[];
    final subscription = repository.watchMyHandle().listen(
      handles.add,
      onError: errors.add,
    );
    await pumpEventQueue();

    expect(handles, ['asha']);
    expect(errors, isEmpty);
    await subscription.cancel();
  });

  group('history pages stay within the engine limit (F1)', () {
    test('a window past 150 messages loads in pages of at most 100', () async {
      api.history = List<bridge_chat.ChatMessageV2>.generate(
        230,
        (index) => confirmed(id: 'm-${230 - index}', sequence: 230 - index),
      );
      final events = <MessageWindow>[];
      final subscription = repository.watchMessages('c-1').listen(events.add);
      await pumpEventQueue();
      expect(events.single.messages, hasLength(50));

      for (var scroll = 0; scroll < 6; scroll++) {
        await repository.loadOlder('c-1');
        await pumpEventQueue();
      }

      expect(api.pages.map((page) => page.limit), everyElement(lessThan(101)));
      final window = events.last;
      expect(window.historyFailure, isNull);
      expect(window.messages, hasLength(230));
      expect(
        window.messages.map((message) => message.sequence),
        List<int>.generate(230, (index) => 230 - index),
      );
      // The 230-message window is read as 100 + 100 + 30 by sequence.
      expect(api.pages.reversed.take(3).toList().reversed, [
        (before: null, limit: 100),
        (before: BigInt.from(131), limit: 100),
        (before: BigInt.from(31), limit: 30),
      ]);

      final pages = api.pages.length;
      await repository.loadOlder('c-1');
      expect(api.pages.length, pages, reason: 'exhausted history');
      await subscription.cancel();
    });
  });

  group('cached and pending messages survive a failed history read (F2)', () {
    test('an empty chat opened offline shows its pending send', () async {
      api.pendingRows = [pendingRow(clientMessageId: 'p-1', body: 'hi')];
      api.historyError = const bridge.BridgeError(
        code: 'network',
        message: 'offline',
      );

      final window = await repository.watchMessages('c-1').first;

      expect(window.messages.map((message) => message.clientMessageId), [
        'p-1',
      ]);
      expect(window.messages.single.status, ChatMessageStatus.pending);
      expect(window.historyFailure?.code, RelayErrorCode.network);
    });

    test(
      'a sparse chat keeps its history and shows a new pending send',
      () async {
        api.history = [
          confirmed(id: 'm-9', sequence: 9),
          confirmed(id: 'm-4', sequence: 4),
        ];
        final events = <MessageWindow>[];
        final subscription = repository.watchMessages('c-1').listen(events.add);
        await pumpEventQueue();
        expect(events.single.messages, hasLength(2));
        expect(events.single.historyFailure, isNull);

        // Offline now: the gap's backfill fails, and a send is queued.
        api.historyError = const bridge.BridgeError(
          code: 'network',
          message: 'offline',
        );
        api.pendingRows = [pendingRow(clientMessageId: 'p-1', body: 'later')];
        api.emitChange('pending', conversationId: 'c-1');
        await pumpEventQueue();

        expect(events, hasLength(2));
        expect(events.last.messages.map((message) => message.clientMessageId), [
          'p-1',
          'm-9',
          'm-4',
        ]);
        expect(events.last.historyFailure?.code, RelayErrorCode.network);

        // Back online: the next read clears the notice.
        api.historyError = null;
        api.emitChange('messages', conversationId: 'c-1');
        await pumpEventQueue();
        expect(events.last.historyFailure, isNull);
        expect(events.last.messages, hasLength(3));
        await subscription.cancel();
      },
    );
  });

  group('initial reads and change events do not race (F10)', () {
    test('a change during the first conversations read reloads', () async {
      api.summaries = [summary(preview: 'old')];
      final gate = api.readGate = Completer<void>();
      api.readStarted = Completer<void>();
      final events = <List<ConversationSummary>>[];
      final subscription = repository.watchConversations().listen(events.add);
      await api.readStarted!.future;

      // Committed after the read took its snapshot, announced before it ends.
      api.summaries = [summary(preview: 'new')];
      api.emitChange('conversations');
      gate.complete();
      await pumpEventQueue();

      expect(events.first.single.lastMessagePreview, 'old');
      expect(events.last.single.lastMessagePreview, 'new');
      await subscription.cancel();
    });

    test('a change during the first messages read reloads', () async {
      api.history = [confirmed(id: 'm-1', sequence: 1)];
      final gate = api.messagesGate = Completer<void>();
      api.messagesStarted = Completer<void>();
      final events = <List<ChatMessage>>[];
      final subscription = repository
          .watchMessageList('c-1')
          .listen(events.add);
      await api.messagesStarted!.future;

      api.history = [
        confirmed(id: 'm-2', sequence: 2),
        confirmed(id: 'm-1', sequence: 1),
      ];
      api.emitChange('messages', conversationId: 'c-1');
      gate.complete();
      await pumpEventQueue();

      expect(events.last.map((message) => message.id), ['m-2', 'm-1']);
      await subscription.cancel();
    });

    /// The engine confirming `p-1` as `m-2`: one transaction inserts the
    /// message and deletes the pending row, then announces both changes.
    void promote() {
      api.pendingRows = [];
      api.history = [
        confirmed(id: 'm-2', sequence: 2, body: 'hi'),
        confirmed(id: 'm-1', sequence: 1),
      ];
      api.emitChange('messages', conversationId: 'c-1');
      api.emitChange('pending', conversationId: 'c-1');
    }

    void holdOneSend() {
      api.history = [confirmed(id: 'm-1', sequence: 1)];
      api.pendingRows = [pendingRow(clientMessageId: 'p-1', body: 'hi')];
    }

    bool twice(List<ChatMessage> messages) =>
        messages.where((message) => message.text == 'hi').length > 1;

    test('a promotion during the confirmed read shows the send once', () async {
      holdOneSend();
      var promoted = false;
      api.onMessages = (_) {
        if (promoted) return;
        promoted = true;
        promote();
      };
      final events = <List<ChatMessage>>[];
      final subscription = repository
          .watchMessageList('c-1')
          .listen(events.add);
      await pumpEventQueue();

      expect(events, isNotEmpty);
      expect(events.where(twice), isEmpty);
      expect(events.last.map((message) => message.clientMessageId), [
        'm-2',
        'm-1',
      ]);
      await subscription.cancel();
    });

    test('a promotion between the reads shows the send once', () async {
      holdOneSend();
      var promoted = false;
      api.onPending = () {
        if (promoted) return;
        promoted = true;
        promote();
      };
      final events = <List<ChatMessage>>[];
      final subscription = repository
          .watchMessageList('c-1')
          .listen(events.add);
      await pumpEventQueue();

      expect(events.where(twice), isEmpty);
      expect(events.last.map((message) => message.clientMessageId), [
        'm-2',
        'm-1',
      ]);
      await subscription.cancel();
    });

    test('confirmed message replaces pending row by client_message_id with no duplicate (F10)', () async {
      api.history = [
        confirmed(
          id: 'm-2',
          clientMessageId: 'p-1',
          sequence: 2,
          mine: true,
          body: 'hi',
        ),
        confirmed(
          id: 'm-1',
          clientMessageId: 'peer-1',
          sequence: 1,
          mine: false,
        ),
      ];
      api.pendingRows = [
        pendingRow(clientMessageId: 'p-1', body: 'hi'),
        pendingRow(clientMessageId: 'p-2', body: 'still queued'),
        // Peer's clientMessageId must never hide our own pending send.
        pendingRow(clientMessageId: 'peer-1', body: 'mine too'),
      ];

      final messages = await repository.watchMessageList('c-1').first;

      expect(messages.map((m) => (m.id, m.clientMessageId, m.status)), [
        ('peer-1', 'peer-1', ChatMessageStatus.pending),
        ('p-2', 'p-2', ChatMessageStatus.pending),
        ('m-2', 'p-1', ChatMessageStatus.sent),
        ('m-1', 'peer-1', ChatMessageStatus.sent),
      ]);
      expect(messages.where((m) => m.text == 'hi'), hasLength(1));
    });
  });

  // The engine works for whoever is signed in, so an operation that still
  // waits in the app when the account changes must not be handed to it.
  group('an operation of an ended account never reaches the engine', () {
    late bool currentAccount;
    late int retryDelays;

    setUp(() {
      currentAccount = true;
      retryDelays = 0;
      repository = BridgeChatRepository(
        api: api,
        keyStore: keyStore,
        dataDirectory: () async => '/tmp/relay-chat-test',
        retryDelay: (_) {
          retryDelays += 1;
          // A loop that never ends fails its test here, instead of spinning.
          if (retryDelays > 20) return Completer<void>().future;
          return Future<void>.delayed(Duration.zero);
        },
        userId: 'a',
        isCurrentAccount: () => currentAccount,
      );
      api
        ..summaries = [summary()]
        ..pendingRows = [pendingRow(status: 'failed')];
    });

    final notSignedIn = throwsA(
      isA<RelayFailure>().having(
        (failure) => failure.code,
        'code',
        RelayErrorCode.notSignedIn,
      ),
    );

    /// Every engine call but `configure`.
    int engineCalls() =>
        api.sent.length +
        api.retried.length +
        (1 - api.pendingRows.length) +
        api.markedRead.length +
        (api.openedHandle == null ? 0 : 1) +
        api.reconnectCalls +
        api.pages.length +
        api.conversationCalls +
        api.refreshCalls +
        api.lookupCalls +
        api.cachedHandleCalls +
        api.openOutcomeCalls +
        api.changesCalls +
        api.statesCalls;

    final operations = <String, Future<Object?> Function()>{
      'send': () => repository.send('c-1', 'For Alice'),
      'retry': () => repository.retry('c-1', 'p-1'),
      'discard': () => repository.discard('c-1', 'p-1'),
      'markRead': () => repository.markRead('c-1', 5),
      'openDirect': () => repository.openDirect('alice'),
      'reconnect': () => repository.reconnect(),
      'loadOlder': () => repository.loadOlder('c-1'),
      'conversation': () => repository.conversation('c-1'),
      'lookup': () => repository.lookup('alice'),
      'openOutcome': () => repository.openOutcome(),
    };
    final watchers = <String, Stream<Object?> Function()>{
      'watchConversations': () => repository.watchConversations(),
      'watchConversation': () => repository.watchConversation('c-1'),
      'watchMessages': () => repository.watchMessages('c-1'),
      'watchMyHandle': () => repository.watchMyHandle(),
      'watchConnection': () => repository.watchConnection(),
    };

    for (final MapEntry(key: name, value: operation) in operations.entries) {
      test('$name waiting for the key', () async {
        keyStore.gate = Completer<void>();
        final result = expectLater(operation(), notSignedIn);
        await pumpEventQueue();

        currentAccount = false;
        keyStore.gate!.complete();
        await result;

        expect(engineCalls(), 0);
        expect(api.configureCalls, 0);
      });

      test('$name waiting for the engine to be configured', () async {
        api.configureGate = Completer<void>();
        final result = expectLater(operation(), notSignedIn);
        await pumpEventQueue();
        expect(api.configureCalls, 1);

        currentAccount = false;
        api.configureGate!.complete();
        await result;

        expect(engineCalls(), 0);
      });
    }

    for (final MapEntry(key: name, value: operation) in {
      'send': () => repository.send('c-1', 'For Alice'),
      'the history read': () => repository.loadOlder('c-1'),
    }.entries) {
      test('$name repeated after an engine restart', () async {
        await repository.reconnect();
        const restarted = bridge.BridgeError(
          code: 'chat_not_configured',
          message: '',
        );
        api
          ..sendError = restarted
          ..historyError = restarted
          ..configureGate = Completer<void>();
        final result = expectLater(operation(), notSignedIn);
        await pumpEventQueue();
        expect(api.configureCalls, 2);
        final reads = api.pages.length;

        currentAccount = false;
        api
          ..sendError = null
          ..historyError = null
          ..configureGate!.complete();
        await result;

        expect(api.sent, isEmpty);
        expect(api.pages, hasLength(reads));
      });
    }

    test('the second step of an operation', () async {
      await repository.reconnect();
      api.openDirectGate = Completer<void>();
      final opened = expectLater(repository.openDirect('alice'), notSignedIn);
      await pumpEventQueue();
      expect(api.openedHandle, 'alice');
      expect(api.conversationCalls, 0);

      currentAccount = false;
      api.openDirectGate!.complete();
      await opened;

      expect(api.conversationCalls, 0);
    });

    // A sign-out is not a failure: the screens get no error from it.
    for (final MapEntry(key: name, value: watch) in watchers.entries) {
      test('$name waiting for the engine, which ends quietly', () async {
        api.configureGate = Completer<void>();
        final events = <Object?>[];
        var done = false;
        final subscription = watch().listen(
          events.add,
          onError: (Object error) => events.add(error),
          onDone: () => done = true,
        );
        addTearDown(subscription.cancel);
        await pumpEventQueue();
        expect(api.configureCalls, 1);

        currentAccount = false;
        api.configureGate!.complete();
        await pumpEventQueue();
        api.emitState('live');
        await pumpEventQueue();

        expect(events, isEmpty);
        expect(done, isTrue);
        expect(engineCalls(), 0);
        expect(retryDelays, 0);
      });

      test('$name while the engine keeps its streams open', () async {
        final events = <Object?>[];
        var done = false;
        final subscription = watch().listen(
          events.add,
          onError: (Object error) => events.add(error),
          onDone: () => done = true,
        );
        addTearDown(subscription.cancel);
        await pumpEventQueue();
        api.emitState('connecting');
        await pumpEventQueue();
        expect(events, isNotEmpty);
        expect(api.isFollowed, isTrue);
        final before = (events.length, engineCalls());

        currentAccount = false;
        api
          ..emitState('live')
          ..emitChange('conversations')
          ..emitChange('messages', conversationId: 'c-1')
          ..emitChange('me');
        await pumpEventQueue();

        expect((events.length, engineCalls()), before);
        expect(done, isTrue);
        expect(api.isFollowed, isFalse);
      });
    }

    test('a list read that is still running ends without an error', () async {
      final gate = api.readGate = Completer<void>();
      api.readStarted = Completer<void>();
      final events = <Object?>[];
      var done = false;
      final subscription = repository.watchConversations().listen(
        events.add,
        onError: (Object error) => events.add(error),
        onDone: () => done = true,
      );
      addTearDown(subscription.cancel);
      await api.readStarted!.future;

      currentAccount = false;
      gate.complete();
      await pumpEventQueue();

      expect(events, isEmpty);
      expect(done, isTrue);
    });

    test('endAccount closes a stream whose read never returns', () async {
      final gate = api.readGate = Completer<void>();
      api.readStarted = Completer<void>();
      final events = <Object?>[];
      var done = false;
      final subscription = repository.watchConversations().listen(
        events.add,
        onError: (Object error) => events.add(error),
        onDone: () => done = true,
      );
      addTearDown(subscription.cancel);
      await api.readStarted!.future;
      expect(api.isFollowed, isTrue);

      repository.endAccount();
      await pumpEventQueue();
      expect(done, isTrue);
      expect(api.isFollowed, isFalse);

      gate.complete();
      await pumpEventQueue();
      expect(events, isEmpty);
      await expectLater(repository.send('c-1', 'For Alice'), notSignedIn);
      expect(api.sent, isEmpty);
    });

    for (final MapEntry(key: name, value: watch) in watchers.entries) {
      test('$name closes at once for a listener that comes after the end, '
          'while the engine is still being configured', () async {
        api.configureGate = Completer<void>();
        final waiting = expectLater(repository.reconnect(), notSignedIn);
        await pumpEventQueue();
        expect(api.configureCalls, 1);

        repository.endAccount();
        final events = <Object?>[];
        var done = false;
        final subscription = watch().listen(
          events.add,
          onError: (Object error) => events.add(error),
          onDone: () => done = true,
        );
        addTearDown(subscription.cancel);
        await pumpEventQueue();
        final closedWhileWaiting = done;

        api.configureGate!.complete();
        await waiting;
        await pumpEventQueue();

        expect(closedWhileWaiting, isTrue);
        expect(events, isEmpty);
        expect(engineCalls(), 0);
        expect(api.configureCalls, 1);
      });
    }

    test('streams that end are not followed again', () async {
      final connection = repository.watchConnection().listen((_) {});
      final conversations = repository.watchConversations().listen((_) {});
      addTearDown(connection.cancel);
      addTearDown(conversations.cancel);
      await pumpEventQueue();
      expect((api.statesCalls, api.changesCalls), (1, 1));

      currentAccount = false;
      await api.dispose();
      await pumpEventQueue();

      expect((api.statesCalls, api.changesCalls), (1, 1));
      expect(api.configureCalls, 1);
      expect(retryDelays, 0);
    });

    test('loops that already wait for the engine end', () async {
      final connection = repository.watchConnection().listen((_) {});
      final conversations = repository.watchConversations().listen((_) {});
      addTearDown(connection.cancel);
      addTearDown(conversations.cancel);
      await pumpEventQueue();
      // The engine stays down, so both loops keep trying.
      api.configureError = const bridge.BridgeError(
        code: 'not_signed_in',
        message: '',
      );
      await api.dispose();
      await pumpEventQueue(times: 3);
      expect(retryDelays, inInclusiveRange(2, 19));

      currentAccount = false;
      final tried = retryDelays;
      final configured = api.configureCalls;
      await pumpEventQueue(times: 40);

      expect(retryDelays, tried);
      expect(api.configureCalls, configured);
    });
  });

  group('local data reset', () {
    late Directory directory;
    late bool currentAccount;
    late File marker;

    setUp(() async {
      directory = await Directory.systemTemp.createTemp('relay-reset-test-');
      currentAccount = true;
      marker = File('${directory.path}/relay-a.db.reset');
      repository = BridgeChatRepository(
        api: api,
        keyStore: keyStore,
        dataDirectory: () async => directory.path,
        userId: 'a',
        isCurrentAccount: () => currentAccount,
      );
    });

    tearDown(() async {
      await directory.delete(recursive: true);
    });

    // Every code of `CoreError::code` and `HttpErrorCode::as_str`, the planned
    // `storage_recovery_blocked` (ADR-043) and one unknown code.
    for (final (code, allowed) in [
      ('storage_corrupt', true),
      ('storage_migration', true),
      ('storage_unreadable', true),
      ('storage_newer_schema', false),
      ('storage', false),
      ('storage_recovery_blocked', false),
      ('storage_unknown', false),
      ('network', false),
      ('not_signed_in', false),
      ('chat_not_configured', false),
      ('invalid_input', false),
      ('internal', false),
      ('invalid_request', false),
      ('invalid_token', false),
      ('invalid_code', false),
      ('invalid_credentials', false),
      ('unauthorized', false),
      ('token_reused', false),
      ('email_not_verified', false),
      ('not_found', false),
      ('handle_taken', false),
      ('device_limit', false),
      ('rate_limited', false),
    ]) {
      test('eligibility and reset honor raw bridge code $code', () async {
        api.openOutcomeError = bridge.BridgeError(code: code, message: '');
        expect(await repository.canResetLocalData(), allowed);
        await expectLater(
          repository.resetLocalData(),
          throwsA(
            isA<RelayFailure>().having(
              (failure) => failure.code,
              'code',
              RelayErrorCode.fromWire(code),
            ),
          ),
        );
        expect(
          await marker.exists(),
          allowed,
          reason: allowed ? 'marker file' : 'no marker file',
        );
      });
    }

    test('healthy open and configure failure do not allow reset', () async {
      expect(await repository.canResetLocalData(), isFalse);
      await repository.resetLocalData();
      expect(await marker.exists(), isFalse);
      api.configureError = const bridge.BridgeError(
        code: 'storage_corrupt',
        message: '',
      );
      expect(await repository.canResetLocalData(), isFalse);
      await expectLater(
        repository.resetLocalData(),
        throwsA(isA<RelayFailure>()),
      );
      expect(await marker.exists(), isFalse);
    });

    test('unreadable key does not configure or write a marker', () async {
      keyStore.readError = const DatabaseKeyCorrupted();
      expect(await repository.canResetLocalData(), isFalse);
      await expectLater(
        repository.resetLocalData(),
        throwsA(isA<RelayFailure>()),
      );
      expect(api.configureCalls, 0);
      expect(await marker.exists(), isFalse);
    });

    test('key is read again even after configuration', () async {
      await repository.openOutcome();
      keyStore.readError = const DatabaseKeyCorrupted();
      await expectLater(
        repository.resetLocalData(),
        throwsA(isA<RelayFailure>()),
      );
      expect(await marker.exists(), isFalse);
    });

    test(
      'account switch before the marker leaves both accounts untouched',
      () async {
        keyStore.gate = Completer<void>();
        api.openOutcomeError = const bridge.BridgeError(
          code: 'storage_corrupt',
          message: '',
        );
        final reset = repository.resetLocalData();
        currentAccount = false;
        keyStore.gate!.complete();
        await reset;
        expect(await marker.exists(), isFalse);
        expect(
          await File('${directory.path}/relay-b.db.reset').exists(),
          isFalse,
        );
      },
    );

    test('successful open removes an unconsumed marker', () async {
      api.onOpenOutcome = () async {
        if (api.openOutcomeCalls == 1) {
          throw const bridge.BridgeError(code: 'storage_corrupt', message: '');
        }
        expect(await marker.exists(), isTrue);
        return api.openOutcomeResult;
      };
      await repository.resetLocalData();
      expect(await marker.exists(), isFalse);
      expect(api.openOutcomeCalls, 2);
    });

    test('a consumed marker is accepted and resets are serialized', () async {
      final gate = Completer<void>();
      final started = Completer<void>();
      api.onOpenOutcome = () async {
        if (api.openOutcomeCalls == 1) {
          throw const bridge.BridgeError(
            code: 'storage_migration',
            message: '',
          );
        }
        expect(await marker.exists(), isTrue);
        started.complete();
        await gate.future;
        await marker.delete();
        return api.openOutcomeResult;
      };
      final first = repository.resetLocalData();
      await started.future;
      final second = repository.resetLocalData();
      gate.complete();
      await Future.wait([first, second]);
      expect(api.openOutcomeCalls, 2);
      expect(await marker.exists(), isFalse);
    });

    /// The first open fails with corruption; [next] answers the one after the
    /// marker was written.
    void corruptThen(Future<bridge_chat.ChatOpenOutcome> Function() next) {
      api.onOpenOutcome = () async {
        if (api.openOutcomeCalls == 1) {
          throw const bridge.BridgeError(code: 'storage_corrupt', message: '');
        }
        return next();
      };
    }

    for (final code in ['storage', 'network', 'not_signed_in', 'internal']) {
      test('$code after the marker withdraws a reset not started', () async {
        final database = File('${directory.path}/relay-a.db');
        await database.writeAsString('healthy');
        corruptThen(() async {
          expect(await marker.exists(), isTrue);
          throw bridge.BridgeError(code: code, message: '');
        });
        await expectLater(
          repository.resetLocalData(),
          throwsA(
            isA<RelayFailure>().having(
              (failure) => failure.code,
              'code',
              RelayErrorCode.fromWire(code),
            ),
          ),
        );
        expect(await marker.exists(), isFalse);
        expect(await database.readAsString(), 'healthy');
      });

      test('$code after the marker keeps a half-done reset', () async {
        final database = File('${directory.path}/relay-a.db');
        await database.writeAsString('damaged');
        corruptThen(() async {
          // Rust deletes the live database first, then fails on another file.
          await database.delete();
          throw bridge.BridgeError(code: code, message: '');
        });
        await expectLater(
          repository.resetLocalData(),
          throwsA(isA<RelayFailure>()),
        );
        expect(await marker.exists(), isTrue);
      });
    }

    test('a failure after a finished reset reports that failure', () async {
      final database = File('${directory.path}/relay-a.db');
      corruptThen(() async {
        await marker.delete();
        await database.writeAsString('fresh');
        throw const bridge.BridgeError(code: 'network', message: '');
      });
      await expectLater(
        repository.resetLocalData(),
        throwsA(
          isA<RelayFailure>().having(
            (failure) => failure.code,
            'code',
            RelayErrorCode.network,
          ),
        ),
      );
      expect(await marker.exists(), isFalse);
      expect(await database.readAsString(), 'fresh');
    });

    test('account switch as the marker is written withdraws it', () async {
      await File('${directory.path}/relay-a.db').writeAsString('damaged');
      repository = BridgeChatRepository(
        api: api,
        keyStore: keyStore,
        dataDirectory: () async => directory.path,
        userId: 'a',
        isCurrentAccount: () => !marker.existsSync(),
      );
      corruptThen(() async => api.openOutcomeResult);
      await repository.resetLocalData();
      expect(await marker.exists(), isFalse);
      expect(api.openOutcomeCalls, 1);
    });

    for (final failed in [false, true]) {
      test('account switch during the open withdraws a marker not used '
          '(other account failed: $failed)', () async {
        await File('${directory.path}/relay-a.db').writeAsString('damaged');
        corruptThen(() async {
          expect(await marker.exists(), isTrue);
          currentAccount = false;
          if (failed) {
            throw const bridge.BridgeError(
              code: 'storage_corrupt',
              message: '',
            );
          }
          return api.openOutcomeResult;
        });
        await repository.resetLocalData();
        expect(await marker.exists(), isFalse);
      });
    }

    test('failed open leaves marker and a later retry can finish', () async {
      api.openOutcomeError = const bridge.BridgeError(
        code: 'storage_unreadable',
        message: '',
      );
      await expectLater(
        repository.resetLocalData(),
        throwsA(isA<RelayFailure>()),
      );
      expect(await marker.exists(), isTrue);
      api.onOpenOutcome = () async {
        await marker.delete();
        return api.openOutcomeResult;
      };
      await repository.resetLocalData();
      expect(await marker.exists(), isFalse);
    });

    test(
      'account switch after marker keeps it for the original account',
      () async {
        api.onOpenOutcome = () async {
          if (api.openOutcomeCalls == 1) {
            throw const bridge.BridgeError(
              code: 'storage_corrupt',
              message: '',
            );
          }
          expect(await marker.exists(), isTrue);
          currentAccount = false;
          return api.openOutcomeResult;
        };
        await repository.resetLocalData();
        expect(await marker.exists(), isTrue);
      },
    );
  });

  group('storage recovery openOutcome (F11)', () {
    test(
      'maps opened and recovered outcomes and suppresses after dismiss',
      () async {
        expect(
          await repository.openOutcome(),
          const StorageOpenOutcome.opened(),
        );

        api.openOutcomeResult = bridge_chat.ChatOpenOutcome(
          recovered: true,
          pendingRestored: BigInt.from(3),
          pendingLost: BigInt.from(2),
        );
        expect(
          await repository.openOutcome(),
          const StorageOpenOutcome(
            recovered: true,
            pendingRestored: 3,
            pendingLost: 2,
          ),
        );

        repository.dismissRecoveryNotice();
        expect(
          await repository.openOutcome(),
          const StorageOpenOutcome.opened(),
        );

        // A later clean open resets dismissal so a future recovery can surface.
        api.openOutcomeResult = bridge_chat.ChatOpenOutcome(
          recovered: false,
          pendingRestored: BigInt.zero,
          pendingLost: BigInt.zero,
        );
        expect(
          await repository.openOutcome(),
          const StorageOpenOutcome.opened(),
        );
      },
    );

    test('a different account can see its recovery after dismissal', () async {
      api.openOutcomeResult = bridge_chat.ChatOpenOutcome(
        recovered: true,
        pendingRestored: BigInt.zero,
        pendingLost: BigInt.one,
      );
      expect((await repository.openOutcome()).recovered, isTrue);
      repository.dismissRecoveryNotice();
      expect((await repository.openOutcome()).recovered, isFalse);

      // Bootstrap creates a new repository when the account changes.
      final nextAccount = BridgeChatRepository(
        api: api,
        keyStore: keyStore,
        dataDirectory: () async => '/tmp/relay-chat-test',
      );
      final outcome = await nextAccount.openOutcome();
      expect(outcome.recovered, isTrue);
      expect(outcome.pendingLost, 1);
    });

    test('maps bridge errors to RelayFailure', () async {
      api.openOutcomeError = const bridge.BridgeError(
        code: 'storage',
        message: 'failed',
      );
      await expectLater(
        repository.openOutcome(),
        throwsA(
          isA<RelayFailure>().having(
            (f) => f.code,
            'code',
            RelayErrorCode.storage,
          ),
        ),
      );
    });
  });
}
