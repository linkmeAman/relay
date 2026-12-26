import 'dart:async';

import 'package:flutter/foundation.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';

import '../../core/errors/relay_failure.dart';
import '../secure_storage/session_store.dart';

enum EngineSessionEventKind { rotated, signedOut }

/// Bridge-free shutdown status consumed by [EngineService] (UIA-015, UIA-036).
enum EngineShutdownStatus { none, running, done, failed }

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

  Future<void> shutdown();

  EngineShutdownStatus shutdownStatus();

  Future<void> waitForShutdown();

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
/// resume, storage attempts to drop the stale stored copy so the next start
/// asks to sign in instead of replaying a used refresh token, and
/// [credentialsUnsaved] (plus [credentialsNotCleared] if cleanup also fails)
/// reports it (CE-042, ADR-017, SEC-027).
///
/// The engine's session stream first replays its current state, then every
/// change. Startup waits for that snapshot before any restore or login can
/// change the account, so an initial `signedOut` never touches storage. A later
/// `signedOut` for the current revision is a sign-out or revocation (a rejected
/// refresh, close code 4002): it reaches [signedOutStream] and clears storage,
/// whether the session came from a rotation or was kept offline and
/// registered through [registerRetainedSession] (CE-043, ADR-017).
class EngineService {
  EngineService({
    required EngineBridge bridge,
    required SessionStore sessionStore,
    required String platform,
    String? deviceName,
    PersistRetryDelay retryDelay = _wait,
    Duration readinessTimeout = const Duration(seconds: 10),
  }) : this._(
         bridge,
         sessionStore,
         platform,
         deviceName,
         retryDelay,
         readinessTimeout,
       );

  EngineService._(
    this._bridge,
    this._sessionStore,
    this._platform,
    this._deviceName,
    this._retryDelay,
    this._readinessTimeout,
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
  final Duration _readinessTimeout;
  final StreamController<int> _signedOutController =
      StreamController<int>.broadcast();
  final StreamController<bool> _unsavedController =
      StreamController<bool>.broadcast();
  final StreamController<bool> _notClearedController =
      StreamController<bool>.broadcast();

  /// The newest rotated session secure storage has not accepted yet.
  StoredSession? _unpersisted;

  /// The session [retryUnsavedCredentials] has a queued or running retry for.
  StoredSession? _retrying;
  StoredSession? _latestSession;
  bool _credentialsUnsaved = false;
  bool _credentialsNotCleared = false;

  /// Later `signedOut` events handled so far; see [signOutCount].
  int _signOuts = 0;

  /// Session events received so far, counted as they arrive and before they
  /// wait in the queue, so a sign-out cleanup can tell that a newer event
  /// (a login's rotation) is already on its way.
  int _receivedEvents = 0;

  /// Set by [registerRetainedSession]; cleared by the next rotation, sign-out
  /// or restart.
  bool _retainedSession = false;

  bool _initialized = false;

  /// The app observer's last call was [pause]. Only the engine knows whether it
  /// is paused; this is kept to pause an engine that starts afterwards.
  bool _pauseWanted = false;
  bool _restarting = false;

  /// Set before every `_bridge.shutdown()` and cleared only when it finishes
  /// cleanly, so a subsequent start or attach finishes the owed stop before
  /// touching the engine.
  ///
  /// If a hot restart creates a fresh [EngineService] and loses this flag,
  /// Rust's `shutdownStatus()` still covers `running` and `failed`; what
  /// remains uncovered across hot restart is only a `begin_shutdown` failure
  /// that left native status as `none` with the old session active.
  bool _stopOwed = false;
  String? _startedServerUrl;
  bool _serverUrlReadFailed = false;
  int _sessionGeneration = 0;
  StreamSubscription<EngineSessionEvent>? _sessionSub;
  Future<void> _startQueue = Future<void>.value();
  Future<void> _eventQueue = Future<void>.value();

  /// Emits the event revision when the engine signs out. Consumers must check
  /// [sessionRevision] before applying an asynchronously delivered notification.
  Stream<int> get signedOutStream => _signedOutController.stream;

  int get sessionRevision => _receivedEvents;

  /// Whether the newest rotated session is still unwritten after every retry
  /// (CE-042).
  bool get credentialsUnsaved => _credentialsUnsaved;

  /// Every change of [credentialsUnsaved].
  Stream<bool> get credentialsUnsavedStream => _unsavedController.stream;

  /// Whether secure storage still holds a stale or signed-out session because
  /// deleting it failed. Local state is signed out after logout, but may remain
  /// signed in after rotation cleanup; remote rejection on the next start is
  /// not guaranteed if revocation did not reach the server (CE-042, CE-043,
  /// SEC-027).
  bool get credentialsNotCleared => _credentialsNotCleared;

  /// Every change of [credentialsNotCleared].
  Stream<bool> get credentialsNotClearedStream => _notClearedController.stream;

  /// How many sign-outs the engine has reported after its initial state.
  /// Read it before a restore, and pass it to [registerRetainedSession].
  int get signOutCount => _signOuts;

  /// Registers the session the engine kept after a transient restore failure.
  /// The engine fires no rotation for it, so this is how the app tells the
  /// event coordination that a session is open (CE-043, ADR-010).
  ///
  /// Returns false when the engine signed out after [signOutsSeen] was read
  /// from [signOutCount]: that session is gone, so the app must not open
  /// signed in. A sign-out handled after a true result reaches
  /// [signedOutStream] as usual.
  bool registerRetainedSession({required int signOutsSeen}) {
    if (signOutsSeen != _signOuts) return false;
    _retainedSession = true;
    return true;
  }

  /// Whether the open session is one the engine kept offline and has not
  /// rotated yet.
  @visibleForTesting
  bool get hasRetainedSession => _retainedSession;

  String? get currentServerUrl => _startedServerUrl;

  /// Whether the last startup read of the saved address failed, so the engine
  /// was left unstarted for restore to read it again and report a storage
  /// failure if it still cannot.
  bool get serverUrlReadFailed => _serverUrlReadFailed;

  /// Records a successful recovery read that found no saved address.
  void noteMissingServerUrl() => _serverUrlReadFailed = false;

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
    String? savedServerUrl;
    if (serverUrl == null) {
      try {
        savedServerUrl = await _sessionStore.readServerUrl();
        if (savedServerUrl == null || savedServerUrl.isEmpty) {
          _serverUrlReadFailed = false;
        }
      } on Object catch (error) {
        _serverUrlReadFailed = true;
        // The type only: storage errors may echo stored values (SEC-001).
        debugPrint(
          'EngineService: reading the server URL failed '
          '(${error.runtimeType})',
        );
        // Start nothing without the saved address: restore reports the
        // storage failure with retry and sign out instead of a dead-end
        // startup error (ADR-033).
        return;
      }
    }
    final targetUrl =
        serverUrl ?? savedServerUrl ?? SecureSessionStore.defaultServerUrl;
    if (targetUrl.isEmpty) {
      // A release build has no default server; start nothing, and let the
      // session controller report "no server" (`ADR-033` §2).
      _startedServerUrl = null;
      return;
    }
    final status = _bridge.shutdownStatus();
    if (!_stopOwed &&
        _startedServerUrl == targetUrl &&
        status != EngineShutdownStatus.running &&
        status != EngineShutdownStatus.failed) {
      if (_sessionSub == null) {
        await _sessionStore.writeServerUrl(targetUrl);
        await _attachSessionStream();
      }
      _serverUrlReadFailed = false;
      return;
    }

    if (_startedServerUrl != null) {
      // Invalidate events already queued from the old stream: they must not
      // run against the next server (they would tag one server's
      // credentials with another server's URL).
      _sessionGeneration += 1;
      _restarting = true;
      _retainedSession = false;
      _latestSession = null;
      _unpersisted = null;
      final cancellation = _cancelSessionSubscription();
      _startedServerUrl = null;
      try {
        await _shutdownEngine();
      } finally {
        _restarting = false;
      }
      await cancellation;
    } else {
      await _finishOwedShutdown();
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
    _applyWantedPause();
    if (serverUrl != null) {
      await _sessionStore.writeServerUrl(activeUrl);
    }
    await _attachSessionStream();
    _serverUrlReadFailed = false;
  }

  Future<void> _attachSessionStream() async {
    final ready = Completer<void>();
    final generation = ++_sessionGeneration;
    final serverUrl = _startedServerUrl;
    var initial = true;
    _sessionSub = _bridge.sessionStream().listen(
      (event) {
        if (_restarting || generation != _sessionGeneration) return;
        // Bind the event to this subscription's generation and server at
        // receipt, before it joins the queue. The first event of a
        // subscription is the engine's current state, not a change.
        final snapshot = initial;
        initial = false;
        final received = ++_receivedEvents;
        if (event.kind == EngineSessionEventKind.rotated &&
            event.session != null &&
            serverUrl != null) {
          _retainedSession = false;
          _latestSession = event.session!.issuedBy(serverUrl);
          _unpersisted = _latestSession;
        } else if (event.kind == EngineSessionEventKind.signedOut &&
            !snapshot) {
          // Revocation reaches the UI before any platform storage work (CE-043).
          _signOuts += 1;
          _retainedSession = false;
          _latestSession = null;
          _unpersisted = null;
          _setCredentialsUnsaved(false);
          if (!_signedOutController.isClosed) {
            _signedOutController.add(received);
          }
        }
        _eventQueue = _eventQueue
            .then(
              (_) => _handleSessionEvent(
                event,
                generation: generation,
                snapshot: snapshot,
                received: received,
              ),
            )
            .catchError((Object error) {
              // The type only; events carry credentials (SEC-001).
              debugPrint(
                'EngineService: a session event failed (${error.runtimeType})',
              );
            });
        // Readiness is about the native read, not pending storage writes from
        // the previous subscription, which a server switch may still drain.
        if (snapshot && !ready.isCompleted) ready.complete();
      },
      onError: (Object _) {
        if (!ready.isCompleted) {
          ready.completeError(const RelayFailure(RelayErrorCode.internal));
        }
      },
      onDone: () {
        if (!ready.isCompleted) {
          ready.completeError(const RelayFailure(RelayErrorCode.internal));
        }
      },
    );
    try {
      await ready.future.timeout(_readinessTimeout);
    } on Object {
      // A failed initial read must not let a later auth call bypass readiness.
      _sessionGeneration += 1;
      _restarting = true;
      _cancelSessionSubscription();
      _startedServerUrl = null;
      try {
        await _shutdownEngine();
      } on Object catch (error) {
        // Keep the original readiness error; only the type is logged (SEC-001).
        debugPrint(
          'EngineService: stopping after failed readiness failed '
          '(${error.runtimeType})',
        );
      } finally {
        _restarting = false;
      }
      rethrow;
    }
  }

  Future<void> _handleSessionEvent(
    EngineSessionEvent event, {
    required int generation,
    required bool snapshot,
    required int received,
  }) async {
    if (_restarting || generation != _sessionGeneration) {
      return;
    }
    if (event.kind == EngineSessionEventKind.rotated && event.session != null) {
      if (received != _receivedEvents) return;
      await _persistNewest(generation, received);
      return;
    }
    if (event.kind == EngineSessionEventKind.signedOut) {
      // A fresh AccountService starts signed out before any login or
      // restore: that snapshot must not wipe the credentials restore needs.
      if (snapshot) return;
      await _clearSignedOut(generation, received);
    }
  }

  /// Deletes the signed-out session from secure storage, retrying after each
  /// [persistRetryDelays] entry. A successor write follows this clear in the
  /// queue. Retries stop if a newer session event arrives. When every
  /// attempt fails, [credentialsNotCleared] reports it
  /// (CE-043, SEC-027).
  Future<void> _clearSignedOut(int generation, int received) async {
    for (var attempt = 0; ; attempt++) {
      if (generation != _sessionGeneration ||
          (attempt > 0 && received != _receivedEvents)) {
        return;
      }
      try {
        await _sessionStore.clearSession();
        _setCredentialsNotCleared(false);
        return;
      } on Object catch (error) {
        // The type only: storage errors may echo stored values (SEC-001).
        debugPrint(
          'EngineService: clearing the signed-out session failed '
          '(${error.runtimeType})',
        );
        if (received != _receivedEvents || generation != _sessionGeneration) {
          return;
        }
        if (attempt >= persistRetryDelays.length) break;
        await _retryDelay(persistRetryDelays[attempt]);
      }
    }
    _setCredentialsNotCleared(true);
  }

  /// Writes the newest rotated session, retrying after each
  /// [persistRetryDelays] entry. When every attempt fails, it attempts to
  /// delete the stale stored copy (which is older than the one the server now
  /// expects, so replaying it on the next start could trip refresh-token reuse
  /// detection), reports [credentialsUnsaved] (and [credentialsNotCleared] if
  /// cleanup also fails), and keeps the newest session in memory for the next
  /// try (CE-042, SEC-027).
  Future<void> _persistNewest(int generation, int revision) async {
    for (var attempt = 0; ; attempt++) {
      final session = _unpersisted;
      if (session == null ||
          generation != _sessionGeneration ||
          revision != _receivedEvents) {
        return;
      }
      try {
        await _sessionStore.writeSession(session);
        if (generation != _sessionGeneration ||
            revision != _receivedEvents ||
            !identical(_unpersisted, session)) {
          return;
        }
        if (identical(_unpersisted, session)) _unpersisted = null;
        _setCredentialsUnsaved(false);
        // The write replaced any signed-out copy a failed delete left.
        _setCredentialsNotCleared(false);
        return;
      } on Object catch (error) {
        // The type only: the session itself is never logged (SEC-001).
        debugPrint(
          'EngineService: writing the rotated session failed '
          '(${error.runtimeType})',
        );
        if (generation != _sessionGeneration ||
            revision != _receivedEvents ||
            _unpersisted == null) {
          return;
        }
        if (attempt >= persistRetryDelays.length) break;
        await _retryDelay(persistRetryDelays[attempt]);
      }
    }
    if (generation != _sessionGeneration ||
        revision != _receivedEvents ||
        _unpersisted == null) {
      return;
    }
    var cleared = false;
    try {
      await _sessionStore.clearSession();
      cleared = true;
    } on Object catch (error) {
      // The type only: storage errors may echo stored values (SEC-001).
      debugPrint(
        'EngineService: clearing the stale session failed '
        '(${error.runtimeType})',
      );
    }
    if (generation == _sessionGeneration &&
        revision == _receivedEvents &&
        _unpersisted != null) {
      _setCredentialsNotCleared(!cleared);
      _setCredentialsUnsaved(true);
    }
  }

  /// Writes a session that secure storage refused earlier again, in order
  /// with the session events (CE-042). Calls made while a retry of the same
  /// session is queued or running share it.
  Future<void> retryUnsavedCredentials() {
    final session = _unpersisted;
    if (session == null || identical(session, _retrying)) return _eventQueue;
    _retrying = session;
    final generation = _sessionGeneration;
    final revision = _receivedEvents;
    _eventQueue = _eventQueue
        .then((_) => _persistNewest(generation, revision))
        .catchError((Object _) {})
        .whenComplete(() {
          if (identical(session, _retrying)) _retrying = null;
        });
    return _eventQueue;
  }

  /// Called inside [coordinateSession]. A delayed auth result may describe a
  /// consumed token; a newer received rotation owns persistence (CE-042).
  Future<SessionIdentity> persistAuthSession(
    StoredSession session, {
    required int afterRevision,
  }) async {
    if (_receivedEvents != afterRevision) {
      final latest = _latestSession;
      if (latest == null || latest.identity != session.identity) {
        throw const RelayFailure(RelayErrorCode.unauthorized);
      }
      session = latest;
      if (_unpersisted == null) {
        _setCredentialsUnsaved(false);
        _setCredentialsNotCleared(false);
        return session.identity;
      }
    } else {
      _receivedEvents += 1;
      _latestSession = session;
      _retainedSession = false;
    }
    final generation = _sessionGeneration;
    final revision = _receivedEvents;
    _unpersisted = session;
    await _persistNewest(generation, revision);
    final current = _latestSession;
    if (generation != _sessionGeneration ||
        current == null ||
        current.identity != session.identity) {
      throw const RelayFailure(RelayErrorCode.unauthorized);
    }
    return current.identity;
  }

  /// Called inside [coordinateSession]; superseded logout commits are skipped
  /// by the controller before reaching this method.
  Future<void> clearSession() async {
    _retainedSession = false;
    _latestSession = null;
    _unpersisted = null;
    _setCredentialsUnsaved(false);
    try {
      await _sessionStore.clearSession();
    } on Object {
      if (_latestSession == null && !_retainedSession) {
        _setCredentialsNotCleared(true);
      }
      rethrow;
    }
    if (_latestSession == null && !_retainedSession) {
      _setCredentialsNotCleared(false);
    }
  }

  void _setCredentialsUnsaved(bool unsaved) {
    if (_credentialsUnsaved == unsaved) return;
    _credentialsUnsaved = unsaved;
    if (!_unsavedController.isClosed) _unsavedController.add(unsaved);
  }

  void _setCredentialsNotCleared(bool notCleared) {
    if (_credentialsNotCleared == notCleared) return;
    _credentialsNotCleared = notCleared;
    if (!_notClearedController.isClosed) {
      _notClearedController.add(notCleared);
    }
  }

  /// Ends this device's session in the engine when the server could not be
  /// told (ADR-017, CE-043): the engine is shut down, which drops its
  /// in-memory credentials and stops the sync driver, and started again on
  /// the same server signed out. Events still queued from the old session are
  /// ignored, so a late rotation can't put credentials back into storage.
  /// Pending sends stay in the local database.
  ///
  /// An engine this service never attached to is shut down too, and not
  /// started again: it may hold a session from before the app was reopened
  /// (CE-010). Shutting down a stopped engine changes nothing.
  Future<void> endLocalSession() {
    final next = _startQueue.then((_) => _endLocalSessionImpl());
    _startQueue = next.catchError((Object _) {});
    return next;
  }

  Future<void>? _cancelSessionSubscription() {
    final cancellation = _sessionSub?.cancel();
    _sessionSub = null;
    // Observe immediately so a cancellation failure while shutdown is awaited
    // never escapes as unhandled; callers that await it still get the error.
    if (cancellation != null) {
      unawaited(cancellation.catchError((Object _) {}));
    }
    return cancellation;
  }

  Future<void> _shutdownEngine() async {
    _stopOwed = true;
    await _bridge.shutdown();
    _stopOwed = false;
  }

  Future<void> _finishOwedShutdown() async {
    switch (_bridge.shutdownStatus()) {
      case EngineShutdownStatus.running:
        await _bridge.waitForShutdown();
        _stopOwed = false;
      case EngineShutdownStatus.failed:
        throw const RelayFailure(RelayErrorCode.internal);
      case EngineShutdownStatus.done:
        _stopOwed = false;
      case EngineShutdownStatus.none:
        if (_stopOwed) await _shutdownEngine();
    }
  }

  Future<void> _endLocalSessionImpl() async {
    _sessionGeneration += 1;
    _retainedSession = false;
    _latestSession = null;
    _unpersisted = null;
    _setCredentialsUnsaved(false);
    final serverUrl = _startedServerUrl;
    _restarting = true;
    final cancellation = _cancelSessionSubscription();
    _startedServerUrl = null;
    try {
      await _shutdownEngine();
    } finally {
      _restarting = false;
    }
    await cancellation;
    if (serverUrl == null) return;
    _bridge.start(
      serverUrl: serverUrl,
      platform: _platform,
      deviceName: _deviceName,
    );
    _startedServerUrl = serverUrl;
    _applyWantedPause();
    await _attachSessionStream();
  }

  /// Pauses a freshly started engine when the app left before or during the
  /// start (CE-047). It runs before anything that can wait or fail; from here
  /// on [pause] reaches the engine itself. The opposite is never done: an
  /// engine attached while paused waits for the app observer's resume
  /// (UIA-037).
  void _applyWantedPause() {
    if (_pauseWanted) _pauseEngine();
  }

  /// Pauses the engine; only the app observer calls it (UIA-037). Without a
  /// started engine, the next start applies it.
  void pause() {
    _pauseWanted = true;
    if (_startedServerUrl != null) _pauseEngine();
  }

  void _pauseEngine() {
    try {
      _bridge.pause();
    } on RelayFailure catch (failure) {
      // The engine is already paused.
      if (failure.code != RelayErrorCode.invalidInput) rethrow;
    }
  }

  /// Resumes the engine; only the app observer calls it (UIA-037). It always
  /// asks a started engine, which may have been paused through an earlier
  /// service: the engine outlives the activity and its Dart side (CE-010).
  void resume() {
    _pauseWanted = false;
    if (_startedServerUrl == null) return;
    try {
      _bridge.resume();
    } on RelayFailure catch (failure) {
      if (failure.code != RelayErrorCode.invalidInput) rethrow;
      // The engine was not paused, so this is no return to the app that calls
      // for another write of unsaved credentials.
      return;
    }
    if (_unpersisted != null) unawaited(retryUnsavedCredentials());
  }

  Future<void> flushEvents() => _eventQueue;

  /// Serializes controller storage/state commits with native session events.
  Future<void> coordinateSession(Future<void> Function() action) {
    final next = _eventQueue.then((_) => action());
    _eventQueue = next.catchError((Object _) {});
    return next;
  }

  Future<void> dispose() async {
    await _sessionSub?.cancel();
    _sessionSub = null;
    await _signedOutController.close();
    await _unsavedController.close();
    await _notClearedController.close();
  }
}

/// Overridden in `main.dart` with the real engine service; `null` in unit tests
/// that use repository fakes without an engine.
final engineServiceProvider = Provider<EngineService?>((ref) => null);
