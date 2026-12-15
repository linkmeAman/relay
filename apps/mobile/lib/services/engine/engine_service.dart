import 'dart:async';

import 'package:flutter/foundation.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';

import '../../core/errors/relay_failure.dart';
import '../secure_storage/session_store.dart';

enum EngineSessionEventKind { rotated, signedOut }

/// Bridge-free session event consumed by [EngineService] (UIA-015, UIA-036).
class EngineSessionEvent {
  const EngineSessionEvent.rotated(StoredSession this.session)
    : kind = EngineSessionEventKind.rotated;

  const EngineSessionEvent.signedOut()
    : kind = EngineSessionEventKind.signedOut,
      session = null;

  final EngineSessionEventKind kind;
  final StoredSession? session;
}

/// Platform/FFI seam for the Rust engine lifecycle and session stream.
abstract class EngineBridge {
  Future<void> init();

  void start({
    required String serverUrl,
    required String platform,
    String? deviceName,
  });

  void pause();

  void resume();

  void shutdown();

  Stream<EngineSessionEvent> sessionStream();
}

/// Waits between attempts to write a rotated session; tests replace it to
/// stay off real timers.
typedef PersistRetryDelay = Future<void> Function(Duration delay);

Future<void> _wait(Duration delay) => Future<void>.delayed(delay);

/// Coordinates Rust engine startup, server URL switching, lifecycle hooks, and
/// `sessionStream` persistence (CONTEXT §13b, §20).
///
/// It is the only place a rotated session crosses from the engine into
/// secure storage. A write that keeps failing is never swallowed: the newest
/// session stays in memory and is written again on the next rotation and on
/// resume, the stale stored copy is dropped so the next start asks to sign in
/// instead of replaying a used refresh token, and [credentialsUnsaved]
/// reports it (CE-042, ADR-017, SEC-027).
class EngineService {
  EngineService({
    required EngineBridge bridge,
    required SessionStore sessionStore,
    required String platform,
    String? deviceName,
    PersistRetryDelay retryDelay = _wait,
  }) : this._(bridge, sessionStore, platform, deviceName, retryDelay);

  EngineService._(
    this._bridge,
    this._sessionStore,
    this._platform,
    this._deviceName,
    this._retryDelay,
  );

  /// Waits before each further write of a rotated session; after the last
  /// one the write is reported as failed.
  static const List<Duration> persistRetryDelays = <Duration>[
    Duration(milliseconds: 250),
    Duration(seconds: 1),
    Duration(seconds: 3),
  ];

  final EngineBridge _bridge;
  final SessionStore _sessionStore;
  final String _platform;
  final String? _deviceName;
  final PersistRetryDelay _retryDelay;
  final StreamController<void> _signedOutController =
      StreamController<void>.broadcast();
  final StreamController<bool> _unsavedController =
      StreamController<bool>.broadcast();

  /// The newest rotated session secure storage has not accepted yet.
  StoredSession? _unpersisted;
  bool _credentialsUnsaved = false;

  bool _initialized = false;
  bool _paused = false;
  bool _restarting = false;
  bool _hasActiveSession = false;
  String? _startedServerUrl;
  int _sessionGeneration = 0;
  StreamSubscription<EngineSessionEvent>? _sessionSub;
  Future<void> _startQueue = Future<void>.value();
  Future<void> _eventQueue = Future<void>.value();

  /// Emits when an active session is signed out or revoked by the engine.
  Stream<void> get signedOutStream => _signedOutController.stream;

  /// Whether the newest rotated session is still unwritten after every retry
  /// (CE-042).
  bool get credentialsUnsaved => _credentialsUnsaved;

  /// Every change of [credentialsUnsaved].
  Stream<bool> get credentialsUnsavedStream => _unsavedController.stream;

  String? get currentServerUrl => _startedServerUrl;

  /// Whether the engine holds a usable server URL; false when startup had none,
  /// so the app starts anyway and asks for one (`ADR-033` §2).
  bool get serverConfigured => _startedServerUrl != null;

  Future<void> init() async {
    if (_initialized) return;
    await _bridge.init();
    _initialized = true;
  }

  /// Starts the engine if stopped, or shuts down and restarts it if [serverUrl]
  /// differs from the active configuration (CONTEXT §20).
  Future<void> ensureStarted([String? serverUrl]) {
    final next = _startQueue.then((_) => _ensureStartedImpl(serverUrl));
    _startQueue = next.catchError((Object _) {});
    return next;
  }

  Future<void> _ensureStartedImpl(String? serverUrl) async {
    await init();
    final targetUrl =
        serverUrl ??
        await _sessionStore.readServerUrl() ??
        SecureSessionStore.defaultServerUrl;
    if (targetUrl.isEmpty) {
      // A release build has no default server; start nothing, and let the
      // session controller report "no server" (`ADR-033` §2).
      _startedServerUrl = null;
      return;
    }
    if (_startedServerUrl == targetUrl) {
      return;
    }

    if (_startedServerUrl != null) {
      // Invalidate events already queued from the old stream: they must not
      // run against the next server (they would tag one server's
      // credentials with another server's URL).
      _sessionGeneration += 1;
      _restarting = true;
      _hasActiveSession = false;
      _paused = false;
      final cancellation = _sessionSub?.cancel();
      _sessionSub = null;
      _startedServerUrl = null;
      try {
        _bridge.shutdown();
      } finally {
        _restarting = false;
      }
      await cancellation;
    }

    var activeUrl = targetUrl;
    try {
      _bridge.start(
        serverUrl: activeUrl,
        platform: _platform,
        deviceName: _deviceName,
      );
    } on RelayFailure catch (failure) {
      // On startup a stored or default URL can be empty, invalid, or not https
      // in release: the app must start anyway and ask for a server
      // (`ADR-033` §2). An explicit call still reports the failure.
      if (serverUrl != null || failure.code != RelayErrorCode.invalidInput) {
        rethrow;
      }
      _startedServerUrl = null;
      return;
    }

    _startedServerUrl = activeUrl;
    _paused = false;
    if (serverUrl != null) {
      await _sessionStore.writeServerUrl(activeUrl);
    }
    _attachSessionStream();
  }

  void _attachSessionStream() {
    final generation = ++_sessionGeneration;
    final serverUrl = _startedServerUrl;
    _sessionSub = _bridge.sessionStream().listen(
      (event) {
        // Bind the event to this subscription's generation and server at
        // receipt, before it joins the queue.
        _eventQueue = _eventQueue
            .then(
              (_) => _handleSessionEvent(
                event,
                generation: generation,
                serverUrl: serverUrl,
              ),
            )
            .catchError((Object _) {});
      },
      onError: (Object _) {
        // Stream shutdown or cancellation during restart is handled by lifecycle.
      },
    );
  }

  Future<void> _handleSessionEvent(
    EngineSessionEvent event, {
    required int generation,
    required String? serverUrl,
  }) async {
    if (_restarting || generation != _sessionGeneration) return;
    if (event.kind == EngineSessionEventKind.rotated && event.session != null) {
      if (serverUrl == null) return;
      _hasActiveSession = true;
      _unpersisted = event.session!.issuedBy(serverUrl);
      await _persistNewest(generation);
      return;
    }
    if (event.kind == EngineSessionEventKind.signedOut) {
      // AccountService's watch channel initializes to SignedOut before any login
      // or restore; do not wipe stored credentials before restore runs.
      if (!_hasActiveSession) return;
      _hasActiveSession = false;
      _unpersisted = null;
      _setCredentialsUnsaved(false);
      await _sessionStore.clearSession();
      if (!_signedOutController.isClosed) {
        _signedOutController.add(null);
      }
    }
  }

  /// Writes the newest rotated session, retrying after each
  /// [persistRetryDelays] entry. When every attempt fails, the stored session
  /// is older than the one the server now expects; replaying it on the next
  /// start would trip refresh-token reuse detection, so it is dropped and the
  /// failure reported, while the newest session stays in memory for the next
  /// try (CE-042, SEC-027).
  Future<void> _persistNewest(int generation) async {
    for (var attempt = 0; ; attempt++) {
      final session = _unpersisted;
      if (session == null || generation != _sessionGeneration) return;
      try {
        await _sessionStore.writeSession(session);
        if (identical(_unpersisted, session)) _unpersisted = null;
        _setCredentialsUnsaved(false);
        return;
      } on Object catch (error) {
        // The type only: the session itself is never logged (SEC-001).
        debugPrint(
          'EngineService: writing the rotated session failed '
          '(${error.runtimeType})',
        );
        if (attempt >= persistRetryDelays.length) break;
        await _retryDelay(persistRetryDelays[attempt]);
      }
    }
    if (generation != _sessionGeneration || _unpersisted == null) return;
    try {
      await _sessionStore.clearSession();
    } on Object {
      // Storage refuses everything; the warning below still stands.
    }
    _setCredentialsUnsaved(true);
  }

  /// Writes a session that secure storage refused earlier again, in order
  /// with the session events (CE-042).
  Future<void> retryUnsavedCredentials() {
    final generation = _sessionGeneration;
    _eventQueue = _eventQueue
        .then((_) => _persistNewest(generation))
        .catchError((Object _) {});
    return _eventQueue;
  }

  void _setCredentialsUnsaved(bool unsaved) {
    if (_credentialsUnsaved == unsaved) return;
    _credentialsUnsaved = unsaved;
    if (!_unsavedController.isClosed) _unsavedController.add(unsaved);
  }

  /// Ends this device's session in the engine when the server could not be
  /// told (ADR-017, CE-043): the engine is shut down, which drops its
  /// in-memory credentials and stops the sync driver, and started again on
  /// the same server signed out. Events still queued from the old session are
  /// ignored, so a late rotation can't put credentials back into storage.
  /// Pending sends stay in the local database.
  Future<void> endLocalSession() {
    final next = _startQueue.then((_) => _endLocalSessionImpl());
    _startQueue = next.catchError((Object _) {});
    return next;
  }

  Future<void> _endLocalSessionImpl() async {
    _sessionGeneration += 1;
    _hasActiveSession = false;
    _unpersisted = null;
    _setCredentialsUnsaved(false);
    final serverUrl = _startedServerUrl;
    if (serverUrl == null) {
      await _eventQueue;
      return;
    }
    _restarting = true;
    final cancellation = _sessionSub?.cancel();
    _sessionSub = null;
    _startedServerUrl = null;
    _paused = false;
    try {
      _bridge.shutdown();
    } finally {
      _restarting = false;
    }
    await cancellation;
    // A write that was already running finishes before the caller clears
    // storage.
    await _eventQueue;
    _bridge.start(
      serverUrl: serverUrl,
      platform: _platform,
      deviceName: _deviceName,
    );
    _startedServerUrl = serverUrl;
    _attachSessionStream();
  }

  void pause() {
    if (_startedServerUrl == null || _paused) return;
    try {
      _bridge.pause();
      _paused = true;
    } on RelayFailure catch (failure) {
      if (failure.code != RelayErrorCode.invalidInput) rethrow;
    }
  }

  void resume() {
    if (_startedServerUrl == null || !_paused) return;
    try {
      _bridge.resume();
      _paused = false;
    } on RelayFailure catch (failure) {
      if (failure.code != RelayErrorCode.invalidInput) rethrow;
      _paused = false;
    }
    if (_unpersisted != null) unawaited(retryUnsavedCredentials());
  }

  Future<void> flushEvents() => _eventQueue;

  Future<void> dispose() async {
    await _sessionSub?.cancel();
    _sessionSub = null;
    await _signedOutController.close();
    await _unsavedController.close();
  }
}

/// Overridden in `main.dart` with the real engine service; `null` in unit tests
/// that use repository fakes without an engine.
final engineServiceProvider = Provider<EngineService?>((ref) => null);
