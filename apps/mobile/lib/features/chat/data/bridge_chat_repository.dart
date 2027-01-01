import 'dart:async';
import 'dart:io';

import '../../../bridge/generated/api.dart' as bridge;
import '../../../bridge/generated/api/chat.dart' as bridge_chat;
import '../../../bridge/generated/api/draft.dart' as bridge_draft;
import '../../../core/errors/bridge_error_mapper.dart';
import '../../../core/errors/relay_failure.dart';
import '../../../services/engine/account_engine.dart';
import '../../../services/local_storage/data_directory.dart';
import '../../../services/secure_storage/database_key_store.dart';
import '../domain/saved_message.dart';
import 'chat_bridge_api.dart';
import 'chat_models.dart';
import 'chat_repository.dart';
import 'draft_models.dart';
import 'message_card_mapper.dart';
import 'saved_messages_repository.dart';

BridgeErrorFields? _unwrapBridgeError(Object error) {
  if (error is bridge.BridgeError) {
    return (code: error.code, message: error.message);
  }
  return null;
}

/// Waits [delay] before the engine is configured and subscribed again after
/// it restarted (CE-020); tests replace it to stay off real timers.
typedef ChatRetryDelay = Future<void> Function(Duration delay);

Future<void> _wait(Duration delay) => Future<void>.delayed(delay);

/// One invalidation on the repository's own bus: an engine change event or a
/// local reload published by [BridgeChatRepository.loadOlder].
typedef _Invalidation = ({String kind, String? conversationId});

/// Keeps at most one unread invalidation while a read is in progress.
({Stream<T> stream, bool Function() waiting, Future<void> Function() close})
_coalescedReads<T>(Stream<_Invalidation> changes, Future<T> Function() read) {
  final reads = StreamController<void>();
  var waiting = false;
  final subscription = changes.listen((_) {
    if (waiting) return;
    waiting = true;
    reads.add(null);
  });
  return (
    stream: reads.stream.asyncMap((_) {
      // The read starts now; a later change must schedule another.
      waiting = false;
      return read();
    }),
    waiting: () => waiting,
    close: () async {
      await subscription.cancel();
      // The controller may never have been listened to after a failed read.
      unawaited(reads.close());
    },
  );
}

/// Parses an RFC3339 timestamp into the device's local zone (UID-015): server
/// times, and pending sends, which the engine stamps as RFC3339 UTC with
/// milliseconds (ADR-032 §4).
DateTime _localTimestamp(String value) {
  return DateTime.tryParse(value)?.toLocal() ?? DateTime.now();
}

/// Reads when the server created a chat (`PRO-010`). Unlike [_localTimestamp] it
/// never answers with another time: no text, text that is no time and a time
/// without a zone are all unknown.
DateTime? _startedAt(String? value) {
  final time = value == null ? null : DateTime.tryParse(value);
  return time != null && time.isUtc ? time : null;
}

/// Maps the engine's sync state to the app's phase (design/14); a state this
/// build does not know keeps the last known phase. `reset_required` is the
/// engine waiting on a server that can't name its snapshot head, which only a
/// server update resolves (ADR-029), so it never reads as "Updating…".
/// `replaced` (close 4012) and `connection_failed` (ADR-042) keep the session
/// and are not a sign-out (ADR-040).
ConnectionPhase? _phase(String state) {
  return switch (state) {
    'live' => ConnectionPhase.live,
    'connecting' => ConnectionPhase.connecting,
    'catching_up' => ConnectionPhase.updating,
    'reset_required' => ConnectionPhase.serverUpdateNeeded,
    'offline' || 'signed_out' => ConnectionPhase.offline,
    'update_required' => ConnectionPhase.updateRequired,
    'replaced' => ConnectionPhase.replaced,
    'connection_failed' => ConnectionPhase.connectionFailed,
    _ => null,
  };
}

/// Bridge-backed [ChatRepository] delegating to the Rust engine through
/// [ChatBridgeApi], which keeps working across engine restarts by configuring
/// and resubscribing again (UIA-015, UIA-018, UIA-029, UID-018, UID-037,
/// CE-020).
///
/// It serves one account only. The engine works for whoever is signed in, so
/// this class checks right before it hands over a call that its account is
/// still the current one, also after a wait and before a repeat. That covers
/// the app's side only: a call already handed over is not taken back, and the
/// engine decides which account it runs for. Once the account has ended,
/// operations fail with `not_signed_in`, nothing is followed or tried again,
/// and every stream closes without an error.
class BridgeChatRepository
    implements ChatRepository, SavedMessagesRepository, AccountEngine {
  BridgeChatRepository({
    ChatBridgeApi api = const FrbChatBridgeApi(),
    required DatabaseKeyStore keyStore,
    DataDirectory dataDirectory = applicationSupportDirectory,
    ChatRetryDelay retryDelay = _wait,
    String? userId,
    bool Function()? isCurrentAccount,
  }) : this._(
         api,
         keyStore,
         dataDirectory,
         retryDelay,
         userId,
         isCurrentAccount,
       );

  BridgeChatRepository._(
    this._api,
    this._keyStore,
    this._dataDirectory,
    this._retryDelay,
    this._userId,
    this._isCurrentAccount,
  );

  /// Newest-first page size of one message window (UIA-029).
  static const int _pageSize = 50;

  /// The most one `chat_messages_v2` call may ask for: the engine refuses more
  /// (relay-protocol `HISTORY_MAX_LIMIT`, ADR-027), so a larger window is
  /// read in pages of at most this many by sequence (UIA-029).
  static const int maxHistoryPage = 100;

  /// Local invalidation kind for a grown window, which no engine event
  /// announces.
  static const String _localMessages = 'local_messages';

  /// Synthetic invalidation published after every resubscription so each
  /// watcher reloads from SQLite (CE-020).
  static const String _resyncAll = 'resync_all';

  /// Wait before each resubscription attempt while the engine stays down,
  /// capped at [_resubscribeDelayCap] (CE-020).
  static const List<Duration> _resubscribeDelays = <Duration>[
    Duration(milliseconds: 250),
    Duration(milliseconds: 500),
    Duration(seconds: 1),
    Duration(seconds: 2),
  ];
  static const Duration _resubscribeDelayCap = Duration(seconds: 5);

  final ChatBridgeApi _api;
  final DatabaseKeyStore _keyStore;
  final DataDirectory _dataDirectory;
  final ChatRetryDelay _retryDelay;
  final String? _userId;
  final bool Function()? _isCurrentAccount;
  Future<void>? _reset;

  /// Messages loaded per conversation: the base page plus older pages
  /// (UIA-029).
  final Map<String, int> _windows = {};
  final Set<String> _exhausted = {};
  int _historyGeneration = 0;

  /// Key bytes and directory of the first successful read, reused by every
  /// later configure (CE-020).
  List<int>? _dbKey;
  String? _dataDir;

  Future<void>? _configuration;

  /// Whether the engine still holds the configuration sent to it; a restart
  /// drops it, so this hint is cleared whenever a restart is observed
  /// (CE-020).
  bool _configured = false;

  Future<void>? _refresh;
  Future<void>? _refreshFollowUp;
  int _conversationWatchers = 0;
  StreamController<_Invalidation>? _bus;
  bool _recoveryDismissed = false;

  /// Set once the account has ended; it never becomes current again.
  bool _ended = false;

  /// Closes each stream a screen still listens to, and the engine's changes.
  final Set<void Function()> _openStreams = {};

  /// Ends this repository with its account: every stream closes at once, even
  /// though the engine may keep its own open.
  void endAccount() {
    _ended = true;
    for (final close in _openStreams.toList()) {
      close();
    }
  }

  /// Passes [source] on for as long as the account lasts, then closes. Neither
  /// late data nor an error follows, because a sign-out is not a failure.
  Stream<T> _untilAccountEnds<T>(Stream<T> source) {
    late final StreamController<T> controller;
    StreamSubscription<T>? subscription;

    void close() {
      _openStreams.remove(close);
      subscription?.cancel().ignore();
      subscription = null;
      unawaited(controller.close());
    }

    controller = StreamController<T>(
      sync: true,
      onListen: () {
        // Nothing to wait for: the account ended before anyone listened.
        if (_accountEnded) return close();
        _openStreams.add(close);
        subscription = source.listen(
          (value) => _accountEnded ? endAccount() : controller.add(value),
          onError: (Object error, StackTrace stackTrace) => _accountEnded
              ? endAccount()
              : controller.addError(error, stackTrace),
          onDone: close,
        );
      },
      onPause: () => subscription?.pause(),
      onResume: () => subscription?.resume(),
      onCancel: () {
        _openStreams.remove(close);
        final active = subscription;
        subscription = null;
        // A read still under way may fail once nobody listens, for example
        // because the session ended. That is nobody's error any more.
        return active?.cancel().catchError((Object _) {});
      },
    );
    return controller.stream;
  }

  /// Subscribes to invalidations before the first query and buffers them,
  /// so a change committed while that query runs still causes a reload
  /// (UIA-027, CE-035).
  @override
  Stream<List<ConversationSummary>> watchConversations() =>
      _untilAccountEnds(_watchConversations());

  Stream<List<ConversationSummary>> _watchConversations() async* {
    await _ensureConfigured();
    final newSession = _conversationWatchers++ == 0;
    final reads = _coalescedReads(
      _invalidations.where(_affectsConversations),
      _conversations,
    );
    try {
      yield await _conversations();
      unawaited(_refreshConversations(followUp: newSession));
      yield* reads.stream;
    } finally {
      _conversationWatchers -= 1;
      await reads.close();
    }
  }

  /// Like [watchConversations], attached before the first read. A failed
  /// history read keeps the pending sends and the history this watcher last
  /// read on screen, with the failure as a notice (UID-017, ADR-010).
  @override
  Stream<MessageWindow> watchMessages(String conversationId) =>
      _untilAccountEnds(_watchMessages(conversationId));

  Stream<MessageWindow> _watchMessages(String conversationId) async* {
    await _ensureConfigured();
    // The history this watcher showed last; it lives only as long as the
    // watching provider (UIA-028).
    var shown = const <bridge_chat.ChatMessageV2>[];
    Future<MessageWindow> load() async {
      final window = await _loadWindow(conversationId, shown: shown);
      shown = window.confirmed;
      return window.timeline;
    }

    final reads = _coalescedReads(
      _invalidations.where(
        (invalidation) => _affectsMessages(invalidation, conversationId),
      ),
      load,
    );
    try {
      yield await load();
      yield* reads.stream;
    } finally {
      await reads.close();
    }
  }

  @override
  Future<ConversationSummary> openDirect(String handle) async {
    await _ensureConfigured();
    final conversationId = await _call(() => _api.openDirect(handle));
    final stored = await conversation(conversationId);
    if (stored != null) return stored;
    return ConversationSummary(
      id: conversationId,
      peerHandle: handle,
      lastActivityAt: DateTime.now(),
    );
  }

  @override
  Future<ConversationSummary?> conversation(String conversationId) async {
    await _ensureConfigured();
    final dto = await _call(() => _api.conversation(conversationId));
    return dto == null ? null : _mapConversation(dto);
  }

  @override
  Stream<ConversationSummary?> watchConversation(String conversationId) =>
      _untilAccountEnds(_watchConversation(conversationId));

  /// Attached before the first read, like [watchConversations]. A change of
  /// messages or pending sends touches neither the name nor the start of a
  /// chat, and the engine announces what else it stored as `conversations`.
  /// However many changes arrive during a read, one more read follows it.
  Stream<ConversationSummary?> _watchConversation(
    String conversationId,
  ) async* {
    await _ensureConfigured();
    final reads = _coalescedReads(
      _invalidations.where(
        (invalidation) =>
            invalidation.kind == 'conversations' ||
            invalidation.kind == _resyncAll,
      ),
      () => conversation(conversationId),
    );
    try {
      try {
        yield await conversation(conversationId);
      } on Object catch (error, stackTrace) {
        if (!reads.waiting()) rethrow;
        // Unlike a throw this does not end the stream, so the read that waits
        // still brings the last state.
        yield* Stream.error(error, stackTrace);
      }
      // A short restart of the engine must not take away what is on screen.
      yield* reads.stream.handleError(
        (Object _) {},
        test: (_) => !_accountEnded,
      );
    } finally {
      await reads.close();
    }
  }

  @override
  Future<void> markRead(String conversationId, int upToSequence) async {
    await _ensureConfigured();
    await _call(
      () => _api.markRead(
        conversationId: conversationId,
        upToSequence: BigInt.from(upToSequence < 0 ? 0 : upToSequence),
      ),
    );
  }

  @override
  Future<void> loadOlder(String conversationId, {int? beforeSequence}) async {
    if (_exhausted.contains(conversationId)) return;
    final generation = _historyGeneration;
    await _ensureConfigured();
    final window = _windows[conversationId] ?? _pageSize;
    final shown = await _fetchWindow(conversationId, window);
    if (shown.length < window) {
      if (generation == _historyGeneration) _exhausted.add(conversationId);
      return;
    }
    var oldest = shown.last.sequence;
    var added = 0;
    var reached =
        beforeSequence == null || oldest <= BigInt.from(beforeSequence);
    while (true) {
      final older = await _fetchMessages(
        conversationId,
        before: oldest,
        limit: _pageSize,
      );
      added += older.length;
      if (older.length < _pageSize) {
        if (generation == _historyGeneration) _exhausted.add(conversationId);
        break;
      }
      oldest = older.last.sequence;
      if (reached) break;
      reached = oldest <= BigInt.from(beforeSequence!);
    }
    if (added == 0) return;
    _windows[conversationId] = window + added;
    _publish(_localMessages, conversationId);
  }

  @override
  Future<void> send(String conversationId, String text) async {
    await _ensureConfigured();
    await _call(() => _api.send(conversationId: conversationId, body: text));
  }

  @override
  Future<OpenedDraft> openDraft(String conversationId) async {
    await _ensureConfigured();
    final opened = await _call(() => _api.openDraft(conversationId));
    // The account can end while the engine answers; its text goes nowhere then.
    _requireAccount();
    return OpenedDraft(
      ticket: opened.ticket,
      text: opened.text,
      sendId: opened.sendId,
    );
  }

  @override
  Future<DraftSaveResult> saveDraft(
    String conversationId, {
    required BigInt ticket,
    required String text,
    bool leaving = false,
  }) async {
    try {
      await _ensureConfigured();
      final saved = await _call(
        () => _api.saveDraft(
          conversationId: conversationId,
          ticket: ticket,
          text: text,
          leaving: leaving,
        ),
      );
      return switch (saved) {
        bridge_draft.DraftSaveResult.saved => DraftSaveResult.saved,
        bridge_draft.DraftSaveResult.tooLong => DraftSaveResult.tooLong,
        bridge_draft.DraftSaveResult.sendUnanswered =>
          DraftSaveResult.sendUnanswered,
        bridge_draft.DraftSaveResult.notOpen => DraftSaveResult.notOpen,
        bridge_draft.DraftSaveResult.replaced => DraftSaveResult.replaced,
        bridge_draft.DraftSaveResult.sessionEnded =>
          DraftSaveResult.sessionEnded,
      };
    } on Object {
      if (_accountEnded) return DraftSaveResult.sessionEnded;
      rethrow;
    }
  }

  @override
  Future<DraftSendResult> sendDraft(
    String conversationId, {
    required BigInt ticket,
    required String sendId,
    required String text,
  }) async {
    // Until the engine has the send, a failure means that nothing was done.
    var handedOver = false;
    try {
      await _ensureConfigured();
      final sent = await _call(() {
        handedOver = true;
        return _api.sendDraft(
          conversationId: conversationId,
          ticket: ticket,
          sendId: sendId,
          text: text,
        );
      });
      return switch (sent.kind) {
        bridge_draft.DraftSendKind.sent => DraftSent(
          nextSendId: sent.sendId!,
          draftKept: sent.draftKept,
        ),
        bridge_draft.DraftSendKind.notSent => DraftNotSent(
          sendId: sent.sendId!,
        ),
        bridge_draft.DraftSendKind.unknown => const DraftSendUnknown(),
        bridge_draft.DraftSendKind.notReached => const DraftSendNotReached(),
        bridge_draft.DraftSendKind.notAccepted => const DraftNotAccepted(),
        bridge_draft.DraftSendKind.notOpen => const DraftSendNotOpen(),
        bridge_draft.DraftSendKind.replaced => const DraftSendReplaced(),
        bridge_draft.DraftSendKind.sessionEnded =>
          const DraftSendSessionEnded(),
      };
    } on Object {
      if (_accountEnded) return const DraftSendSessionEnded();
      return handedOver
          ? const DraftSendNoAnswer()
          : const DraftSendNotReached();
    }
  }

  @override
  Future<void> retry(String conversationId, String clientMessageId) async {
    await _ensureConfigured();
    await _call(
      () => _api.retry(
        conversationId: conversationId,
        clientMessageId: clientMessageId,
      ),
    );
  }

  @override
  Future<void> discard(String conversationId, String clientMessageId) async {
    await _ensureConfigured();
    await _call(
      () => _api.discard(
        conversationId: conversationId,
        clientMessageId: clientMessageId,
      ),
    );
  }

  @override
  Future<void> reconnect() async {
    await _ensureConfigured();
    await _call(_api.reconnect);
  }

  @override
  Stream<ConnectionPhase> watchConnection() =>
      _untilAccountEnds(_watchConnection());

  Stream<ConnectionPhase> _watchConnection() {
    late final StreamController<ConnectionPhase> controller;
    var attempt = 0;
    var generation = 0;
    var cancelled = false;
    StreamSubscription<bridge_chat.ChatSyncState>? subscription;

    /// Waits with backoff until the engine is configured again; false when
    /// nobody listens any more (CE-020).
    Future<bool> reconnect(int current) async {
      while (!cancelled && !_accountEnded && current == generation) {
        await _retryDelay(_resubscribeDelay(attempt));
        if (cancelled || _accountEnded || current != generation) return false;
        try {
          await _reconfigure();
        } on Object {
          // Signed out or still restarting: retry while someone listens.
          attempt += 1;
          continue;
        }
        attempt = 0;
        return true;
      }
      return false;
    }

    /// Follows the engine's states; after a restart it reports the lost
    /// connection, configures the engine again, and resubscribes with
    /// backoff (CE-020).
    Future<void> follow({required bool restart}) async {
      final current = ++generation;
      if (cancelled) return;
      if (_accountEnded) return endAccount();
      if (restart) {
        _configured = false;
        controller.add(ConnectionPhase.offline);
        if (!await reconnect(current)) {
          if (_accountEnded) endAccount();
          return;
        }
        if (cancelled || current != generation) return;
      }
      subscription = _api.states().listen(
        (state) {
          attempt = 0;
          final phase = _phase(state.state);
          if (!cancelled && phase != null) controller.add(phase);
        },
        // A dead stream is a restart as well: the runtime cleared the chat
        // configuration and ended the subscription (CE-020).
        onError: (Object _) => unawaited(follow(restart: true)),
        onDone: () => unawaited(follow(restart: true)),
        cancelOnError: true,
      );
    }

    /// Configures the engine and starts following its states, backing off
    /// while it stays down (CE-020).
    Future<void> start() async {
      try {
        await _ensureConfigured();
      } on Object {
        // Not configured yet (offline or signed out): retry while listening.
        await follow(restart: true);
        return;
      }
      await follow(restart: false);
    }

    controller = StreamController<ConnectionPhase>(
      onListen: () => unawaited(start()),
      onCancel: () {
        generation += 1;
        cancelled = true;
        final active = subscription;
        subscription = null;
        return active?.cancel();
      },
    );
    return controller.stream;
  }

  @override
  Future<bool> isSelf(String handle) async {
    return await lookup(handle) is UserIsSelf;
  }

  @override
  Future<UserLookupResult> lookup(String handle) async {
    await _ensureConfigured();
    final selfId = await _call(_api.currentUserId);
    final String userId;
    try {
      userId = await _call(() => _api.lookupUserId(handle));
    } on RelayFailure catch (failure) {
      if (failure.code == RelayErrorCode.notFound) return const UserNotFound();
      rethrow;
    }
    return userId == selfId ? const UserIsSelf() : UserFound(handle);
  }

  @override
  Stream<String?> watchMyHandle() => _untilAccountEnds(_watchMyHandle());

  Stream<String?> _watchMyHandle() async* {
    await _ensureConfigured();
    // Subscribed before the refresh, so the `me` change it causes is never
    // missed; the buffer holds it until the cached value has been yielded.
    final reads = _coalescedReads(
      _invalidations.where(_affectsMyHandle),
      () => _call(_api.cachedMyHandle),
    );
    try {
      yield await _call(_api.cachedMyHandle);
      unawaited(_refreshMyHandle());
      yield* reads.stream;
    } finally {
      await reads.close();
    }
  }

  /// Refreshes `/v1/me` once; the engine announces a changed handle with a
  /// `me` change, and a failure keeps the cached value (ADR-031, UID-017).
  Future<void> _refreshMyHandle() {
    return _call(_api.refreshMyHandle)
        .then<void>((_) {}, onError: (Object _) {});
  }

  @override
  Future<StorageOpenOutcome> openOutcome() async {
    if (_recoveryDismissed) return const StorageOpenOutcome.opened();
    await _ensureConfigured();
    final dto = await _call(_api.openOutcome);
    if (_recoveryDismissed) return const StorageOpenOutcome.opened();
    if (!dto.recovered) {
      _recoveryDismissed = false;
      return const StorageOpenOutcome.opened();
    }
    return StorageOpenOutcome(
      recovered: true,
      pendingRestored: dto.pendingRestored.toInt(),
      pendingLost: dto.pendingLost.toInt(),
    );
  }

  /// The only open failures a reset may answer: the file itself is damaged or
  /// unreadable. Every other code may leave healthy data behind (ADR-043,
  /// CE-024).
  static const Set<String> _resettableCodes = {
    'storage_corrupt',
    'storage_migration',
    'storage_unreadable',
  };

  /// Whether the account this repository was built for has signed out or
  /// changed.
  bool get _accountEnded => _ended || !(_isCurrentAccount?.call() ?? true);

  void _requireAccount() {
    if (_accountEnded) throw const RelayFailure(RelayErrorCode.notSignedIn);
  }

  bool get _ownsAccount =>
      _userId != null && !_ended && (_isCurrentAccount?.call() ?? false);

  Future<void> _prepareReset() async {
    try {
      _dbKey = await _keyStore.readOrCreate();
    } on Object {
      throw const RelayFailure(RelayErrorCode.storage);
    }
    await _reconfigure();
  }

  // Inspect the bridge code before the normal storage-error mapping.
  Future<bool> _failedResettableOpen() async {
    try {
      await _api.openOutcome();
      return false;
    } on bridge.BridgeError catch (error) {
      if (_resettableCodes.contains(error.code)) return true;
      throw mapBridgeError(code: error.code, message: error.message);
    } on RelayFailure {
      rethrow;
    } on Object {
      throw const RelayFailure(RelayErrorCode.internal);
    }
  }

  @override
  Future<bool> canResetLocalData() async {
    if (!_ownsAccount) return false;
    try {
      await _prepareReset();
      if (!_ownsAccount) return false;
      final failed = await _failedResettableOpen();
      return failed && _ownsAccount;
    } on Object {
      return false;
    }
  }

  @override
  Future<void> resetLocalData() {
    final active = _reset;
    if (active != null) return active;
    late final Future<void> future;
    future = _resetLocalData().whenComplete(() {
      if (identical(_reset, future)) _reset = null;
    });
    _reset = future;
    return future;
  }

  Future<void> _resetLocalData() async {
    if (!_ownsAccount) return;
    try {
      await _prepareReset();
    } on RelayFailure {
      if (!_ownsAccount) return;
      rethrow;
    }
    if (!_ownsAccount) return;
    if (!await _failedResettableOpen()) {
      if (_ownsAccount) _reloadAfterReset();
      return;
    }
    if (!_ownsAccount) return;
    final marker = File('$_dataDir/relay-$_userId.db.reset');
    final bool failed;
    try {
      await marker.writeAsString('', flush: true);
      if (!_ownsAccount) return await _withdrawMarker(marker);
      failed = await _failedResettableOpen();
    } on Object catch (error) {
      await _withdrawMarker(marker);
      if (error is RelayFailure) rethrow;
      throw const RelayFailure(RelayErrorCode.storage);
    }
    if (!_ownsAccount) return _withdrawMarker(marker);
    if (failed) throw const RelayFailure(RelayErrorCode.storage);
    try {
      if (await marker.exists()) await marker.delete();
    } on FileSystemException {
      throw const RelayFailure(RelayErrorCode.storage);
    }
    if (_ownsAccount) _reloadAfterReset();
  }

  /// Takes back a reset that has not started, so its marker can't delete a
  /// working database later. Rust deletes the live database first
  /// (`finish_reset`): once that file is gone, the marker stays and the next
  /// open finishes the reset.
  Future<void> _withdrawMarker(File marker) async {
    try {
      final started = !await File('$_dataDir/relay-$_userId.db').exists();
      if (!started) await marker.delete();
    } on FileSystemException {
      // The marker is gone already: Rust finished the reset.
    }
  }

  void _reloadAfterReset() {
    _windows.clear();
    _exhausted.clear();
    _publish(_resyncAll, null);
  }

  @override
  void dismissRecoveryNotice() {
    _recoveryDismissed = true;
  }

  /// Ensures the engine holds the chat configuration before a public
  /// operation or a (re)subscription (CE-020).
  Future<void> _ensureConfigured() {
    return _configured ? Future<void>.value() : _reconfigure();
  }

  /// Configures the engine, sharing one in-flight attempt across a burst of
  /// calls; a failure leaves the engine unconfigured for the next call
  /// (CE-020).
  Future<void> _reconfigure() async {
    final inFlight = _configuration;
    if (inFlight != null) {
      await inFlight;
      return;
    }
    final future = _configure();
    _configuration = future;
    try {
      await future;
      _configured = true;
    } on Object {
      _configured = false;
      rethrow;
    } finally {
      if (identical(_configuration, future)) {
        _configuration = null;
      }
    }
  }

  Future<void> _configure() async {
    final List<int> dbKey;
    try {
      dbKey = _dbKey ??= await _keyStore.readOrCreate();
    } on Object {
      throw const RelayFailure(RelayErrorCode.storage);
    }
    final dataDir = _dataDir ??= await _dataDirectory();
    _requireAccount();
    await guardBridgeCall(
      () => _api.configure(dataDir: dataDir, dbKey: dbKey),
      unwrapBridgeError: _unwrapBridgeError,
    );
  }

  /// Runs one bridge call, configuring the engine again and retrying once
  /// when it reports that a restart dropped the chat configuration (CE-020).
  /// Both times it first checks the account, with nothing awaited in between.
  Future<T> _call<T>(Future<T> Function() action) {
    return guardBridgeCall(() async {
      _requireAccount();
      try {
        return await action();
      } on Object catch (error) {
        final fields = _unwrapBridgeError(error);
        if (fields == null ||
            RelayErrorCode.fromWire(fields.code) !=
                RelayErrorCode.chatNotConfigured) {
          rethrow;
        }
        _configured = false;
        await _ensureConfigured();
        _requireAccount();
        return action();
      }
    }, unwrapBridgeError: _unwrapBridgeError);
  }

  /// Saving, parking and restoring reach the app as `messages` changes of the
  /// chat they belong to (ADR-080). That the other person deleted the account
  /// can arrive as a change of the chat list alone.
  @override
  Stream<void> watchChanges() => _untilAccountEnds(
    _invalidations
        .where(
          (event) =>
              event.kind == 'messages' ||
              event.kind == 'conversations' ||
              event.kind == _resyncAll,
        )
        .map((_) {}),
  );

  @override
  Future<SavedMessages> savedMessages({
    String? conversationId,
    String? query,
  }) async {
    final rows = await runForAccount(
      () => _api.savedMessages(conversationId: conversationId, query: query),
    );
    return SavedMessages(
      items: [
        for (final row in rows.items)
          SavedMessage(
            messageId: row.messageId,
            conversationId: row.conversationId,
            peerName: row.peerName,
            peerDeleted: row.peerDeleted,
            senderIsMe: row.senderIsMe,
            text: row.text,
            sentAt: _localTimestamp(row.sentAt),
            savedAt: _localTimestamp(row.savedAt),
          ),
      ],
      unavailable: [
        for (final row in rows.unavailable)
          UnavailableSavedMessage(
            messageId: row.messageId,
            conversationId: row.conversationId,
            savedAt: _localTimestamp(row.savedAt),
          ),
      ],
    );
  }

  @override
  Future<SaveMessageResult> saveMessage(
    String conversationId,
    String messageId,
  ) async => switch (await runForAccount(
    () => _api.saveMessage(conversationId, messageId),
  )) {
    bridge_chat.SaveMessageOutcome.saved => SaveMessageResult.saved,
    bridge_chat.SaveMessageOutcome.full => SaveMessageResult.full,
    bridge_chat.SaveMessageOutcome.notAvailable =>
      SaveMessageResult.notAvailable,
  };

  @override
  Future<void> unsaveMessage(String messageId) =>
      runForAccount(() => _api.unsaveMessage(messageId));

  /// The engine loads one page per call, so nothing more is asked for once
  /// [cancelled] completes or the account ends.
  @override
  Future<LoadSavedMessageResult> loadSavedMessage(
    String conversationId,
    String messageId,
    Future<void> cancelled,
  ) async {
    var stopped = false;
    unawaited(cancelled.then((_) => stopped = true));
    // Lets a cancellation from before this call arrive first.
    await Future<void>.value();
    while (!stopped) {
      final result = await runForAccount(
        () => _api.loadSavedMessage(conversationId, messageId),
      );
      if (stopped) break;
      switch (result) {
        case bridge_chat.LoadSavedMessageOutcome.loaded:
          return LoadSavedMessageResult.loaded;
        case bridge_chat.LoadSavedMessageOutcome.gone:
          return LoadSavedMessageResult.gone;
        case bridge_chat.LoadSavedMessageOutcome.more:
          break;
      }
    }
    throw StateError('Saved message loading cancelled');
  }

  /// Reads the pending sends after the confirmed messages, for the reason
  /// [_loadWindow] gives.
  @override
  Future<MessageWindow?> messagesBackTo(
    String conversationId,
    String messageId,
  ) async {
    final rows = await runForAccount(
      () => _api.messagesBackTo(conversationId, messageId),
    );
    if (rows == null) return null;
    final pending = await runForAccount(() => _api.pending(conversationId));
    return MessageWindow(
      _mapTimeline(conversationId, pending: pending, confirmed: rows),
    );
  }

  @override
  Future<T> runForAccount<T>(Future<T> Function() action) async {
    final T answer;
    try {
      await _ensureConfigured();
      answer = await _call(action);
    } on RelayFailure {
      _requireAccount();
      rethrow;
    }
    _requireAccount();
    return answer;
  }

  @override
  Stream<T> watchForAccount<T>(Stream<T> Function() source) =>
      _untilAccountEnds(_followed(source));

  Stream<T> _followed<T>(Stream<T> Function() source) async* {
    var attempt = 0;
    var again = false;
    while (!_accountEnded) {
      try {
        await _ensureConfigured();
        // A stream can't say why it ended. This local call can: it configures
        // the engine again only if the engine says a restart dropped that.
        if (again) await _call(_api.openOutcome);
        _requireAccount();
        yield* source()
            .map((value) {
              attempt = 0;
              return value;
            })
            .handleError((Object error) {
              final fields = _unwrapBridgeError(error);
              throw fields == null
                  ? const RelayFailure(RelayErrorCode.internal)
                  : mapBridgeError(code: fields.code, message: fields.message);
            });
      } on RelayFailure {
        // Not configured, or the engine failed: tried again below.
      }
      if (_accountEnded) return;
      again = true;
      await _retryDelay(_resubscribeDelay(attempt++));
    }
  }

  /// Wait before the resubscription attempt after [attempt] consecutive
  /// failures (CE-020).
  static Duration _resubscribeDelay(int attempt) {
    return attempt < _resubscribeDelays.length
        ? _resubscribeDelays[attempt]
        : _resubscribeDelayCap;
  }

  /// Refreshes every conversation page, sharing one in-flight call across
  /// concurrent watchers; a failure is ignored because the local pages still
  /// render (UID-017).
  Future<void> _refreshConversations({bool followUp = false}) {
    final inFlight = _refresh;
    if (inFlight != null) {
      if (!followUp) return inFlight;
      return _refreshFollowUp ??= inFlight.then((_) {
        _refreshFollowUp = null;
        return _refreshConversations();
      });
    }
    late final Future<void> future;
    future = _runRefresh().whenComplete(() {
      if (identical(_refresh, future)) _refresh = null;
    });
    _refresh = future;
    return future;
  }

  Future<void> _runRefresh() async {
    try {
      await _call(_api.refreshConversations);
    } on Object {
      // Local pages still render when refresh fails (UID-017).
    }
  }

  Future<List<ConversationSummary>> _conversations() async {
    final dtos = await _call(_api.conversations);
    return _mapConversations(dtos);
  }

  /// Reads the confirmed window first and the pending sends after it. The
  /// engine confirms a send and deletes its pending row in one transaction,
  /// so a send seen pending here was not yet in the window read before it:
  /// a promotion between the reads can't show the message twice. One that
  /// lands between them is missing for one read, until the `messages` and
  /// `pending` changes it emits reload the window (CE-035, UIA-017).
  ///
  /// A failed history read keeps the rows read so far, then the older part of
  /// [shown], and reports the failure next to them (UID-017, ADR-010).
  Future<({List<bridge_chat.ChatMessageV2> confirmed, MessageWindow timeline})>
  _loadWindow(
    String conversationId, {
    required List<bridge_chat.ChatMessageV2> shown,
  }) async {
    final rows = <bridge_chat.ChatMessageV2>[];
    RelayFailure? historyFailure;
    try {
      await _fetchWindow(
        conversationId,
        _windows[conversationId] ?? _pageSize,
        into: rows,
      );
    } on RelayFailure catch (failure) {
      historyFailure = failure;
      final oldest = rows.isEmpty ? null : rows.last.sequence;
      rows.addAll(
        oldest == null
            ? shown
            : shown.where((message) => message.sequence < oldest),
      );
    }
    final pending = await _call(() => _api.pending(conversationId));
    return (
      confirmed: List<bridge_chat.ChatMessageV2>.unmodifiable(rows),
      timeline: MessageWindow(
        _mapTimeline(conversationId, pending: pending, confirmed: rows),
        historyFailure: historyFailure,
      ),
    );
  }

  /// The newest [size] confirmed messages, newest first, read in pages of at
  /// most [maxHistoryPage], each one before the oldest sequence of the page
  /// above it (UIA-029, ADR-027). Rows land in [into] as pages arrive, so a
  /// caller still holds the pages read before a failure.
  Future<List<bridge_chat.ChatMessageV2>> _fetchWindow(
    String conversationId,
    int size, {
    List<bridge_chat.ChatMessageV2>? into,
  }) async {
    final rows = into ?? <bridge_chat.ChatMessageV2>[];
    BigInt? before;
    while (rows.length < size) {
      final remaining = size - rows.length;
      final limit = remaining < maxHistoryPage ? remaining : maxHistoryPage;
      final page = await _fetchMessages(
        conversationId,
        before: before,
        limit: limit,
      );
      rows.addAll(page);
      if (page.length < limit) break;
      before = page.last.sequence;
    }
    return rows;
  }

  Future<List<bridge_chat.ChatMessageV2>> _fetchMessages(
    String conversationId, {
    BigInt? before,
    required int limit,
  }) {
    return _call(
      () => _api.messages(
        conversationId: conversationId,
        before: before,
        limit: limit,
      ),
    );
  }

  /// Engine invalidations forwarded onto the repository's own bus, plus the
  /// local reloads published when a window grows (UIA-029). The bus survives
  /// engine restarts: watchers stay subscribed and reload after the engine is
  /// configured and subscribed again (CE-020).
  Stream<_Invalidation> get _invalidations {
    if (_accountEnded) return const Stream<_Invalidation>.empty();
    final existing = _bus;
    if (existing != null) return existing.stream;

    late final StreamController<_Invalidation> controller;
    var attempt = 0;
    var generation = 0;
    StreamSubscription<bridge_chat.ChatChangeEvent>? subscription;

    bool alive() =>
        !_accountEnded && !controller.isClosed && identical(_bus, controller);

    /// Waits with backoff until the engine is configured again; false when
    /// nobody listens any more (CE-020).
    Future<bool> reconnect(int current) async {
      while (alive() && current == generation) {
        await _retryDelay(_resubscribeDelay(attempt));
        if (!alive() || current != generation) return false;
        try {
          await _reconfigure();
        } on Object {
          // Signed out or still restarting: retry while someone listens.
          attempt += 1;
          continue;
        }
        attempt = 0;
        return true;
      }
      return false;
    }

    /// Subscribes to the engine's invalidations; after a restart it configures
    /// the engine again, resubscribes with backoff, and reloads every watcher
    /// (CE-020).
    Future<void> follow({required bool restart}) async {
      final current = ++generation;
      if (_accountEnded) return endAccount();
      if (!alive()) return;
      if (restart) {
        _configured = false;
        if (!await reconnect(current)) {
          if (_accountEnded) endAccount();
          return;
        }
        if (!alive() || current != generation) return;
      }
      subscription = _api.changes().listen(
        (event) {
          attempt = 0;
          if (_accountEnded) return endAccount();
          if (!alive()) return;
          _historyGeneration += 1;
          if (event.kind == _resyncAll) {
            _exhausted.clear();
            if (_conversationWatchers > 0) {
              unawaited(_refreshConversations(followUp: true));
            }
          } else if (event.kind == 'messages') {
            _exhausted.remove(event.conversationId);
          }
          controller.add((
            kind: event.kind,
            conversationId: event.conversationId,
          ));
        },
        // Invalidations carry no user-facing data; a failure there must not
        // tear down the timeline (UID-017), so it resubscribes instead.
        onError: (Object _) => unawaited(follow(restart: true)),
        onDone: () => unawaited(follow(restart: true)),
        cancelOnError: true,
      );
      if (restart) {
        _historyGeneration += 1;
        _exhausted.clear();
        if (_conversationWatchers > 0) {
          unawaited(_refreshConversations(followUp: true));
        }
        controller.add((kind: _resyncAll, conversationId: null));
      }
    }

    // A watcher that still waits for a read lets go of the bus only after it.
    void close() {
      _openStreams.remove(close);
      generation += 1;
      subscription?.cancel().ignore();
      subscription = null;
      if (identical(_bus, controller)) _bus = null;
      unawaited(controller.close());
    }

    controller = StreamController<_Invalidation>.broadcast(
      onListen: () {
        _openStreams.add(close);
        unawaited(follow(restart: false));
      },
      onCancel: () async {
        _openStreams.remove(close);
        generation += 1;
        final active = subscription;
        subscription = null;
        if (identical(_bus, controller)) _bus = null;
        await active?.cancel();
      },
    );
    _bus = controller;
    return controller.stream;
  }

  void _publish(String kind, String? conversationId) {
    _historyGeneration += 1;
    final bus = _bus;
    if (bus == null || bus.isClosed) return;
    bus.add((kind: kind, conversationId: conversationId));
  }

  /// Pending changes count too: the list previews pending and failed sends
  /// (ADR-032 §3).
  static bool _affectsConversations(_Invalidation invalidation) {
    return invalidation.kind == 'conversations' ||
        invalidation.kind == 'messages' ||
        invalidation.kind == 'pending' ||
        invalidation.kind == _resyncAll;
  }

  static bool _affectsMyHandle(_Invalidation invalidation) {
    return invalidation.kind == 'me' || invalidation.kind == _resyncAll;
  }

  static bool _affectsMessages(
    _Invalidation invalidation,
    String conversationId,
  ) {
    if (invalidation.kind == _resyncAll) return true;
    // A pending change without a conversation means any of them (ADR-032 §3).
    if (invalidation.kind == 'pending' && invalidation.conversationId == null) {
      return true;
    }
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
      peerUserId: dto.peerUserId,
      peerHandle: dto.peerHandle,
      peerDeleted: dto.peerDeleted,
      lastActivityAt: _localTimestamp(dto.lastActivity),
      startedAt: _startedAt(dto.createdAt),
      lastMessagePreview: dto.lastMessagePreview,
      previewKind: _previewKind(dto.lastMessageKind),
      previewState: _previewState(dto.lastMessageState),
      unreadCount: dto.unreadCount,
      lastSequence: dto.lastSequence.toInt(),
      lastReadSequence: dto.lastReadSequence.toInt(),
      draftPreview: dto.draftPreview,
      contactState: _contactState(dto.contactState),
      lastMessageCard: mapMessageCard(dto.lastMessageCard),
    );
  }

  /// Null stays null: the server is too old to tell (ADR-063).
  static ContactState? _contactState(bridge_chat.ChatContactState? dto) {
    if (dto == null) return null;
    return ContactState(
      blockedByMe: dto.blockedByMe,
      endedByMe: dto.endedByMe,
      canBlock: dto.canBlock,
      canReport: dto.canReport,
    );
  }

  /// A kind this build doesn't know shows as an empty preview.
  static PreviewKind _previewKind(String kind) {
    return switch (kind) {
      'self' => PreviewKind.self,
      'peer' => PreviewKind.peer,
      'parked' => PreviewKind.parked,
      _ => PreviewKind.none,
    };
  }

  /// A state this build doesn't know shows no delivery indicator.
  static PreviewState _previewState(String state) {
    return switch (state) {
      'pending' => PreviewState.pending,
      'failed' => PreviewState.failed,
      'sent' => PreviewState.sent,
      _ => PreviewState.none,
    };
  }

  /// Pending rows on top of the confirmed page, both newest first, with rows
  /// the engine has already accepted dropped.
  static List<ChatMessage> _mapTimeline(
    String conversationId, {
    required List<bridge_chat.PendingMessage> pending,
    required List<bridge_chat.ChatMessageV2> confirmed,
  }) {
    final knownIds = <String>{};
    final knownClientIds = <String>{};
    final messages = <ChatMessage>[];
    for (final dto in confirmed) {
      if (knownIds.add(dto.id)) {
        if (dto.senderIsSelf) {
          knownClientIds.add(dto.clientMessageId);
        }
        messages.add(_mapConfirmed(conversationId, dto));
      }
    }
    final pendingMessages = <ChatMessage>[];
    for (final dto in pending.reversed) {
      if (knownClientIds.add(dto.clientMessageId) &&
          !knownIds.contains(dto.clientMessageId)) {
        pendingMessages.add(_mapPending(dto));
      }
    }
    return [...pendingMessages, ...messages];
  }

  static ChatMessage _mapConfirmed(
    String conversationId,
    bridge_chat.ChatMessageV2 dto,
  ) {
    return ChatMessage(
      id: dto.id,
      clientMessageId: dto.clientMessageId,
      conversationId: conversationId,
      senderIsMe: dto.senderIsSelf,
      text: dto.parked ? null : dto.body,
      sentAt: _localTimestamp(dto.createdAt),
      sequence: dto.sequence.toInt(),
      status: switch (dto.status) {
        'delivered' when dto.senderIsSelf => ChatMessageStatus.delivered,
        'read' when dto.senderIsSelf => ChatMessageStatus.read,
        _ => ChatMessageStatus.sent,
      },
      parked: dto.parked,
      saved: dto.saved,
      card: mapMessageCard(dto.card),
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
      card: mapMessageCard(dto.card),
    );
  }
}
