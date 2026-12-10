import 'dart:async';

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

/// Coordinates Rust engine startup, server URL switching, lifecycle hooks, and
/// `sessionStream` persistence (CONTEXT §13b, §20).
class EngineService {
  EngineService({
    required EngineBridge bridge,
    required SessionStore sessionStore,
    required String platform,
    String? deviceName,
  }) : this._(bridge, sessionStore, platform, deviceName);

  EngineService._(
    this._bridge,
    this._sessionStore,
    this._platform,
    this._deviceName,
  );

  final EngineBridge _bridge;
  final SessionStore _sessionStore;
  final String _platform;
  final String? _deviceName;
  final StreamController<void> _signedOutController =
      StreamController<void>.broadcast();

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
      await _sessionStore.writeSession(event.session!.issuedBy(serverUrl));
      return;
    }
    if (event.kind == EngineSessionEventKind.signedOut) {
      // AccountService's watch channel initializes to SignedOut before any login
      // or restore; do not wipe stored credentials before restore runs.
      if (!_hasActiveSession) return;
      _hasActiveSession = false;
      await _sessionStore.clearSession();
      if (!_signedOutController.isClosed) {
        _signedOutController.add(null);
      }
    }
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
  }

  Future<void> flushEvents() => _eventQueue;

  Future<void> dispose() async {
    await _sessionSub?.cancel();
    _sessionSub = null;
    await _signedOutController.close();
  }
}

/// Overridden in `main.dart` with the real engine service; `null` in unit tests
/// that use repository fakes without an engine.
final engineServiceProvider = Provider<EngineService?>((ref) => null);
