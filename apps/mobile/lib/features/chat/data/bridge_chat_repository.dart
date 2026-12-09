import 'dart:async';

import 'package:path_provider/path_provider.dart';

import '../../../bridge/generated/api.dart' as bridge;
import '../../../bridge/generated/api/chat.dart' as bridge_chat;
import '../../../core/errors/bridge_error_mapper.dart';
import '../../../core/errors/relay_failure.dart';
import '../../../services/secure_storage/database_key_store.dart';
import 'chat_bridge_api.dart';
import 'chat_models.dart';
import 'chat_repository.dart';

BridgeErrorFields? _unwrapBridgeError(Object error) {
  if (error is bridge.BridgeError) {
    return (code: error.code, message: error.message);
  }
  return null;
}

/// Resolves the private directory the engine keeps its SQLite database in
/// (CE-020).
typedef ChatDataDirectory = Future<String> Function();

Future<String> _applicationSupportDirectory() async {
  final directory = await getApplicationSupportDirectory();
  return directory.path;
}

/// One invalidation on the repository's own bus: an engine change event or a
/// local reload published by [BridgeChatRepository.loadOlder].
typedef _Invalidation = ({String kind, String? conversationId});

/// Parses an RFC3339 server timestamp into the device's local zone (UID-015).
DateTime _localTimestamp(String value) {
  return DateTime.tryParse(value)?.toLocal() ?? DateTime.now();
}

/// Bridge-backed [ChatRepository] delegating to the Rust engine through
/// [ChatBridgeApi] (UIA-015, UIA-018, UIA-029, UID-018, UID-037, CE-020).
class BridgeChatRepository implements ChatRepository {
  BridgeChatRepository({
    ChatBridgeApi api = const FrbChatBridgeApi(),
    required DatabaseKeyStore keyStore,
    ChatDataDirectory dataDirectory = _applicationSupportDirectory,
  }) : this._(api, keyStore, dataDirectory);

  BridgeChatRepository._(this._api, this._keyStore, this._dataDirectory);

  /// Newest-first page size of one message window (UIA-029).
  static const int _pageSize = 50;

  /// Local invalidation kind for a grown window, which no engine event
  /// announces.
  static const String _localMessages = 'local_messages';

  final ChatBridgeApi _api;
  final DatabaseKeyStore _keyStore;
  final ChatDataDirectory _dataDirectory;

  /// Messages loaded per conversation: the base page plus older pages
  /// (UIA-029).
  final Map<String, int> _windows = {};

  Future<void>? _configuration;
  Future<void>? _refresh;
  StreamController<_Invalidation>? _bus;

  @override
  Stream<List<ConversationSummary>> watchConversations() async* {
    await _ensureConfigured();
    yield await _conversations();
    unawaited(_refreshConversations());
    yield* _invalidations
        .where(_affectsConversations)
        .asyncMap((_) => _conversations());
  }

  @override
  Stream<List<ChatMessage>> watchMessages(String conversationId) async* {
    await _ensureConfigured();
    yield await _loadWindow(conversationId);
    yield* _invalidations
        .where((invalidation) => _affectsMessages(invalidation, conversationId))
        .asyncMap((_) => _loadWindow(conversationId));
  }

  @override
  Future<ConversationSummary> openDirect(String handle) async {
    await _ensureConfigured();
    final conversationId = await guardBridgeCall(
      () => _api.openDirect(handle),
      unwrapBridgeError: _unwrapBridgeError,
    );
    for (final summary in await _conversations()) {
      if (summary.id == conversationId) return summary;
    }
    return ConversationSummary(
      id: conversationId,
      peerHandle: handle,
      lastActivityAt: DateTime.now(),
    );
  }

  @override
  Future<void> loadOlder(String conversationId) async {
    await _ensureConfigured();
    final window = _windows[conversationId] ?? _pageSize;
    final shown = await _fetchMessages(conversationId, limit: window);
    if (shown.isEmpty) return;
    final older = await _fetchMessages(
      conversationId,
      before: shown.last.sequence,
      limit: _pageSize,
    );
    if (older.isEmpty) return;
    _windows[conversationId] = window + older.length;
    _publish(_localMessages, conversationId);
  }

  @override
  Future<void> send(String conversationId, String text) async {
    await _ensureConfigured();
    await guardBridgeCall(
      () => _api.send(conversationId: conversationId, body: text),
      unwrapBridgeError: _unwrapBridgeError,
    );
  }

  @override
  Future<void> retry(String conversationId, String clientMessageId) async {
    await _ensureConfigured();
    await guardBridgeCall(
      () => _api.retry(
        conversationId: conversationId,
        clientMessageId: clientMessageId,
      ),
      unwrapBridgeError: _unwrapBridgeError,
    );
  }

  @override
  Stream<bool> watchConnected() async* {
    await _ensureConfigured();
    yield* _api.states().map((state) => state.state == 'live');
  }

  @override
  Future<bool> isSelf(String handle) async {
    await _ensureConfigured();
    final selfId = await guardBridgeCall(
      _api.currentUserId,
      unwrapBridgeError: _unwrapBridgeError,
    );
    final String userId;
    try {
      userId = await guardBridgeCall(
        () => _api.lookupUserId(handle),
        unwrapBridgeError: _unwrapBridgeError,
      );
    } on RelayFailure catch (failure) {
      if (failure.code == RelayErrorCode.notFound) return false;
      rethrow;
    }
    return userId == selfId;
  }

  /// Configures the engine once per successful attempt; a failed attempt is
  /// retried by the next call (CE-020).
  Future<void> _ensureConfigured() async {
    final inFlight = _configuration;
    if (inFlight != null) {
      await inFlight;
      return;
    }
    final future = _configure();
    _configuration = future;
    try {
      await future;
    } on Object catch (_) {
      if (identical(_configuration, future)) {
        _configuration = null;
      }
      rethrow;
    }
  }

  Future<void> _configure() async {
    final dbKey = await _keyStore.readOrCreate();
    final dataDir = await _dataDirectory();
    await guardBridgeCall(
      () => _api.configure(dataDir: dataDir, dbKey: dbKey),
      unwrapBridgeError: _unwrapBridgeError,
    );
  }

  /// Refreshes every conversation page once; a failure is ignored because the
  /// local pages still render (UID-017).
  Future<void> _refreshConversations() {
    final inFlight = _refresh;
    if (inFlight != null) return inFlight;
    final future = guardBridgeCall(
      _api.refreshConversations,
      unwrapBridgeError: _unwrapBridgeError,
    ).catchError((Object _) {});
    _refresh = future;
    return future;
  }

  Future<List<ConversationSummary>> _conversations() async {
    final dtos = await guardBridgeCall(
      _api.conversations,
      unwrapBridgeError: _unwrapBridgeError,
    );
    return _mapConversations(dtos);
  }

  Future<List<ChatMessage>> _loadWindow(String conversationId) async {
    final pending = await guardBridgeCall(
      () => _api.pending(conversationId),
      unwrapBridgeError: _unwrapBridgeError,
    );
    final confirmed = await _fetchMessages(
      conversationId,
      limit: _windows[conversationId] ?? _pageSize,
    );
    return _mapTimeline(conversationId, pending: pending, confirmed: confirmed);
  }

  Future<List<bridge_chat.ChatMessage>> _fetchMessages(
    String conversationId, {
    BigInt? before,
    required int limit,
  }) {
    return guardBridgeCall(
      () => _api.messages(
        conversationId: conversationId,
        before: before,
        limit: limit,
      ),
      unwrapBridgeError: _unwrapBridgeError,
    );
  }

  /// Engine invalidations forwarded onto the repository's own bus, plus the
  /// local reloads published when a window grows (UIA-029).
  Stream<_Invalidation> get _invalidations {
    final existing = _bus;
    if (existing != null) return existing.stream;

    late final StreamController<_Invalidation> controller;
    StreamSubscription<bridge_chat.ChatChangeEvent>? subscription;
    controller = StreamController<_Invalidation>.broadcast(
      onListen: () {
        subscription = _api.changes().listen(
          (event) => controller.add((
            kind: event.kind,
            conversationId: event.conversationId,
          )),
          // Invalidations carry no user-facing data; a failure there must not
          // tear down the timeline (UID-017).
          onError: (Object _) {},
          onDone: () {
            subscription = null;
            if (identical(_bus, controller)) _bus = null;
            controller.close();
          },
        );
      },
      onCancel: () async {
        final active = subscription;
        subscription = null;
        if (identical(_bus, controller)) _bus = null;
        await active?.cancel();
      },
    );
    _bus = controller;
    return controller.stream;
  }

  void _publish(String kind, String conversationId) {
    final bus = _bus;
    if (bus == null || bus.isClosed) return;
    bus.add((kind: kind, conversationId: conversationId));
  }

  static bool _affectsConversations(_Invalidation invalidation) {
    return invalidation.kind == 'conversations' ||
        invalidation.kind == 'messages' ||
        invalidation.kind == 'resync_all';
  }

  static bool _affectsMessages(
    _Invalidation invalidation,
    String conversationId,
  ) {
    if (invalidation.kind == 'resync_all') return true;
    if (invalidation.kind != 'messages' &&
        invalidation.kind != 'pending' &&
        invalidation.kind != _localMessages) {
      return false;
    }
    return invalidation.conversationId == conversationId;
  }

  static List<ConversationSummary> _mapConversations(
    List<bridge_chat.ChatSummary> dtos,
  ) {
    return dtos.map(_mapConversation).toList(growable: false);
  }

  static ConversationSummary _mapConversation(bridge_chat.ChatSummary dto) {
    return ConversationSummary(
      id: dto.id,
      peerHandle: dto.peerHandle,
      lastActivityAt: _localTimestamp(dto.lastActivity),
    );
  }

  /// Pending rows on top of the confirmed page, both newest first, with rows
  /// the engine has already accepted dropped.
  static List<ChatMessage> _mapTimeline(
    String conversationId, {
    required List<bridge_chat.PendingMessage> pending,
    required List<bridge_chat.ChatMessage> confirmed,
  }) {
    final knownIds = <String>{};
    final messages = <ChatMessage>[];
    for (final dto in confirmed) {
      if (knownIds.add(dto.id)) {
        messages.add(_mapConfirmed(conversationId, dto));
      }
    }
    final pendingMessages = <ChatMessage>[];
    for (final dto in pending.reversed) {
      if (knownIds.add(dto.clientMessageId)) {
        pendingMessages.add(_mapPending(dto));
      }
    }
    return [...pendingMessages, ...messages];
  }

  static ChatMessage _mapConfirmed(
    String conversationId,
    bridge_chat.ChatMessage dto,
  ) {
    return ChatMessage(
      id: dto.id,
      clientMessageId: dto.id,
      conversationId: conversationId,
      senderIsMe: dto.senderIsSelf,
      text: dto.parked ? null : dto.body,
      sentAt: _localTimestamp(dto.createdAt),
      sequence: dto.sequence.toInt(),
      status: ChatMessageStatus.sent,
      parked: dto.parked,
    );
  }

  static ChatMessage _mapPending(bridge_chat.PendingMessage dto) {
    return ChatMessage(
      id: dto.clientMessageId,
      clientMessageId: dto.clientMessageId,
      conversationId: dto.conversationId,
      senderIsMe: true,
      text: dto.body,
      sentAt: _localTimestamp(dto.createdAt),
      status: dto.status == 'failed'
          ? ChatMessageStatus.failed
          : ChatMessageStatus.pending,
    );
  }
}
