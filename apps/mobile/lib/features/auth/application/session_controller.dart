import 'dart:async';

import 'package:flutter/foundation.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';

import '../../../core/errors/relay_failure.dart';
import '../../../services/engine/engine_service.dart';
import '../../../services/secure_storage/session_store.dart';
import '../data/auth_repository.dart';
import 'session_state.dart';

enum ServerSaveResult { saved, sessionStored }

final sessionControllerProvider =
    NotifierProvider<SessionController, SessionState>(SessionController.new);

/// Owns restore-on-start, login and logout (UIA-033 redirect guard source).
class SessionController extends Notifier<SessionState> {
  static String get defaultServerUrl => SecureSessionStore.defaultServerUrl;

  /// How long Boot may wait for [restore] before the app offers retry
  /// instead (`design/13` §1).
  static const Duration restoreTimeout = Duration(seconds: 10);

  /// How long a sign-out waits for the engine to end its own session.
  static const Duration engineSignOutLimit = Duration(seconds: 3);

  // Sign-out waits for an account request of up to three 10-second calls;
  // stopping sooner could prevent the server from being told.
  static const Duration localSignOutLimit = Duration(seconds: 35);

  // Three server requests can take up to 30 seconds after the local report.
  static const Duration signOutAnswerLimit = Duration(seconds: 35);

  // Warn if clearing or a preceding storage write takes this long.
  static const Duration clearNoticeLimit = Duration(seconds: 10);

  final Set<Timer> _clearTimers = {};

  bool _clearOwed = false;
  int _clearGeneration = 0;

  /// The run of the newest [logout] that is not over. An older one that ends
  /// meanwhile must not clear it.
  int? _logoutRun;

  bool get _loggingOut => _logoutRun != null;

  /// The run of the newest [logout] until it has cleared the credentials, which
  /// is after [_logoutRun] ends.
  int? _signOutRun;

  /// Set while a sign-out ends the session in the engine. The next sign-in and
  /// restore wait for it, so it can't reach their session.
  Future<void>? _engineEnding;

  /// Bumped by each [restore] and by its timeout, so a late result never
  /// overwrites a newer state.
  int _restoreRun = 0;
  int? _restoreRetryRun;

  /// Serializes storage commits from restore runs. A commit queued by a
  /// superseded run is skipped when its turn comes, and a commit already
  /// running finishes before the newer run's commit starts, so a late
  /// restore can neither overwrite nor clear a newer session.
  Future<void> _storageQueue = Future<void>.value();

  Future<void> _commitStorage(int run, Future<void> Function() action) =>
      _enqueueStorage(() async {
        if (run != _restoreRun) return;
        await action();
      });

  /// Runs [action] after every storage commit already queued, so login and
  /// logout writes never interleave with a restore write still in flight.
  Future<void> _enqueueStorage(Future<void> Function() action) {
    final next = _storageQueue.then((_) {
      final engine = ref.read(engineServiceProvider);
      return engine == null ? action() : engine.coordinateSession(action);
    });
    _storageQueue = next.catchError((Object _) {});
    return next;
  }

  bool get _unsavedCredentials =>
      ref.read(engineServiceProvider)?.credentialsUnsaved ??
      state.credentialsUnsaved;

  bool get _notClearedCredentials =>
      (ref.read(engineServiceProvider)?.credentialsNotCleared ?? false) ||
      state.credentialsNotCleared;

  Future<void> _clearSession() {
    final engine = ref.read(engineServiceProvider);
    return engine == null
        ? ref.read(sessionStoreProvider).clearSession()
        : engine.clearSession();
  }

  Future<SessionIdentity> _persistSession(
    StoredSession session,
    int authRevision,
  ) async {
    final engine = ref.read(engineServiceProvider);
    if (engine != null) {
      return engine.persistAuthSession(session, afterRevision: authRevision);
    }
    await ref.read(sessionStoreProvider).writeSession(session);
    return session.identity;
  }

  @override
  SessionState build() {
    ref.onDispose(() {
      for (final timer in _clearTimers) {
        timer.cancel();
      }
      _clearTimers.clear();
    });
    final engine = ref.watch(engineServiceProvider);
    if (engine != null) {
      final sub = engine.signedOutStream.listen((revision) {
        if (revision == engine.sessionRevision &&
            !_loggingOut &&
            state.status == SessionStatus.signedIn) {
          _restoreRun += 1;
          state = SessionState(
            status: SessionStatus.signedOut,
            failure: const RelayFailure(RelayErrorCode.unauthorized),
            serverConfigured: state.serverConfigured,
            credentialsNotCleared: engine.credentialsNotCleared,
          );
        }
      });
      ref.onDispose(sub.cancel);
      // A rotated session that secure storage refused is reported, never
      // swallowed (CE-042, SEC-027).
      final unsaved = engine.credentialsUnsavedStream.listen((unsaved) {
        if (state.credentialsUnsaved == unsaved) return;
        state = state.copyWith(credentialsUnsaved: unsaved);
      });
      ref.onDispose(unsaved.cancel);
      // A signed-out session secure storage would not delete is reported
      // too; the app stays signed out (CE-043).
      final notCleared = engine.credentialsNotClearedStream.listen((value) {
        if (state.credentialsNotCleared == value) return;
        state = state.copyWith(credentialsNotCleared: value);
      });
      ref.onDispose(notCleared.cancel);
    }
    return SessionState(
      status: SessionStatus.unknown,
      serverConfigured: engine?.serverConfigured ?? true,
      credentialsUnsaved: engine?.credentialsUnsaved ?? false,
      credentialsNotCleared: engine?.credentialsNotCleared ?? false,
    );
  }

  Future<String> savedServerUrl() async =>
      await ref.read(sessionStoreProvider).readServerUrl() ?? defaultServerUrl;

  Future<ServerSaveResult> saveServerUrl(String serverUrl) async {
    final trimmed = serverUrl.trim();
    if (trimmed.isEmpty) {
      throw const RelayFailure(RelayErrorCode.invalidInput);
    }
    final store = ref.read(sessionStoreProvider);
    // The server is fixed while a session is stored: switching it would send
    // this device's credentials somewhere else (`ADR-033` §2).
    if (await store.readSession() != null) {
      return ServerSaveResult.sessionStored;
    }
    // Restart the engine on the new server before persisting it, so a refused
    // address surfaces here as the sheet's error (`design/13` §3).
    await ref.read(engineServiceProvider)?.ensureStarted(trimmed);
    await _enqueueStorage(() => store.writeServerUrl(trimmed));
    state = state.copyWith(serverConfigured: true);
    return ServerSaveResult.saved;
  }

  /// Reads the stored session and refreshes it on app start (CONTEXT §13b).
  /// Rejected credentials clear storage and return to login; transient errors
  /// retain the stored session and expose retry UI.
  ///
  /// Reads or a refresh exceeding [restoreTimeout] fail with `network`; a
  /// stale result cannot change storage or state. Storage commits have no
  /// deadline.
  ///
  /// Does nothing while a sign-out runs: the user confirmed that one, so it wins
  /// over every restore and retry. It gives way only to a later [login].
  Future<void> restore() async {
    if (_signOutRun != null && _signOutRun == _restoreRun) return;
    final retry = state.status == SessionStatus.restoreFailed;
    if (retry) {
      if (_restoreRetryRun == _restoreRun) return;
      state = state.copyWith(busy: true);
    }
    final run = ++_restoreRun;
    if (retry) _restoreRetryRun = run;
    try {
      final ending = _engineEnding;
      if (ending != null) {
        await ending;
        if (run != _restoreRun) return;
      }
      await _restoreWithErrors(run);
    } finally {
      if (_restoreRetryRun == run) _restoreRetryRun = null;
    }
  }

  Future<void> _restoreWithErrors(int run) async {
    try {
      if (_clearOwed) {
        await _clearOwedSession(run);
        if (run != _restoreRun) return;
        if (_clearOwed) {
          state = state.copyWith(status: SessionStatus.signedOut, busy: false);
          return;
        }
      }
      await _restore(run);
    } on TimeoutException {
      if (run != _restoreRun) return;
      _restoreRun += 1;
      state = SessionState(
        status: SessionStatus.restoreFailed,
        failure: const RelayFailure(RelayErrorCode.network),
        serverConfigured: state.serverConfigured,
        credentialsUnsaved: _unsavedCredentials,
        credentialsNotCleared: _notClearedCredentials,
      );
    } on RelayFailure catch (failure) {
      if (run != _restoreRun) return;
      state = SessionState(
        status: SessionStatus.restoreFailed,
        failure: failure,
        serverConfigured: state.serverConfigured,
        credentialsUnsaved: _unsavedCredentials,
        credentialsNotCleared: _notClearedCredentials,
      );
    } on Object {
      if (run != _restoreRun) return;
      state = SessionState(
        status: SessionStatus.restoreFailed,
        failure: const RelayFailure(RelayErrorCode.internal),
        serverConfigured: state.serverConfigured,
        credentialsUnsaved: _unsavedCredentials,
        credentialsNotCleared: _notClearedCredentials,
      );
    }
  }

  Future<void> _restore(int run) async {
    void emit(SessionState next) {
      if (run == _restoreRun) state = next;
    }

    final store = ref.read(sessionStoreProvider);
    final engine = ref.read(engineServiceProvider);
    final addressUnreadable = engine?.serverUrlReadFailed ?? false;
    final signOutsSeen = engine?.signOutCount ?? 0;
    final (stored, savedUrl) = await (() async {
      try {
        final session = await store.readSession();
        if (run != _restoreRun) return (session, null);
        if (session == null && !addressUnreadable) return (session, null);
        return (session, await store.readServerUrl());
      } on RelayFailure {
        rethrow;
      } on Object {
        // A failed secure-storage read is neither signed out nor a missing
        // session; it must surface as a retryable storage failure.
        throw const RelayFailure(RelayErrorCode.storage);
      }
    })().timeout(restoreTimeout);
    if (run != _restoreRun) return;
    if (stored == null && !addressUnreadable) {
      emit(state.copyWith(status: SessionStatus.signedOut, busy: false));
      return;
    }
    emit(state.copyWith(busy: true, clearFailure: true));
    if (stored == null) {
      if (savedUrl == null || savedUrl.isEmpty) engine?.noteMissingServerUrl();
      final serverUrl = savedUrl ?? SecureSessionStore.defaultServerUrl;
      if (serverUrl.isNotEmpty) {
        try {
          await engine?.ensureStarted(serverUrl);
        } on RelayFailure catch (failure) {
          if (failure.code != RelayErrorCode.invalidInput ||
              engine?.currentServerUrl != null) {
            rethrow;
          }
          if (run != _restoreRun) return;
          emit(
            state.copyWith(
              status: SessionStatus.signedOut,
              busy: false,
              serverConfigured: false,
            ),
          );
          return;
        }
      }
      if (run != _restoreRun) return;
      emit(
        state.copyWith(
          status: SessionStatus.signedOut,
          busy: false,
          serverConfigured: serverUrl.isNotEmpty,
        ),
      );
      return;
    }
    try {
      final serverUrl = savedUrl ?? SecureSessionStore.defaultServerUrl;
      if (run != _restoreRun) return;
      if (serverUrl.isEmpty) {
        // No server is configured: sign out and let Welcome ask for one
        // (`ADR-033` §2).
        await _commitStorage(run, _clearSession);
        emit(
          const SessionState(
            status: SessionStatus.signedOut,
            serverConfigured: false,
          ),
        );
        return;
      }
      if (stored.serverUrl != serverUrl) {
        // A session is only ever sent back to the server that issued it, so a
        // session from another server is cleared locally and never sent there
        // (`ADR-033` §2).
        await _commitStorage(run, _clearSession);
        emit(
          const SessionState(
            status: SessionStatus.signedOut,
            serverConfigured: true,
          ),
        );
        return;
      }
      await engine?.ensureStarted(serverUrl);
      if (run != _restoreRun) return;
      final authRevision = engine?.sessionRevision ?? 0;
      final rotated =
          (await ref
                  .read(authRepositoryProvider)
                  .restore(
                    serverUrl: serverUrl,
                    session: stored,
                    isCurrent: () => run == _restoreRun,
                  )
                  .timeout(restoreTimeout))
              .issuedBy(serverUrl);
      if (run != _restoreRun) return;
      await _commitStorage(run, () async {
        await _checkRevocation(engine, signOutsSeen);
        final identity = await _persistSession(rotated, authRevision);
        await _checkRevocation(engine, signOutsSeen);
        emit(
          SessionState(
            status: SessionStatus.signedIn,
            identity: identity,
            serverConfigured: true,
            credentialsUnsaved: engine?.credentialsUnsaved ?? false,
            credentialsNotCleared: engine?.credentialsNotCleared ?? false,
          ),
        );
      });
    } on RelayFailure catch (failure) {
      if (run != _restoreRun) return;
      if (_isRejectedCredentials(failure.code)) {
        try {
          await _commitStorage(run, _clearSession);
          emit(
            SessionState(
              status: SessionStatus.signedOut,
              failure: failure,
              serverConfigured: true,
            ),
          );
        } on Object {
          emit(
            SessionState(
              status: SessionStatus.restoreFailed,
              failure: const RelayFailure(RelayErrorCode.internal),
              serverConfigured: state.serverConfigured,
              credentialsUnsaved: _unsavedCredentials,
              credentialsNotCleared: _notClearedCredentials,
            ),
          );
        }
      } else {
        final offline = _isTransient(failure.code)
            ? await _offlineIdentity(stored)
            : null;
        if (run != _restoreRun) return;
        // The engine fires no rotation for a session it kept offline, so it
        // is registered here; a sign-out the engine reports from now on ends
        // it like any other. If the engine already signed it out, the app
        // opens signed out (CE-043, ADR-017). No await between registering
        // and emitting, so a later sign-out always finds the app signed in.
        if (offline != null &&
            engine != null &&
            !engine.registerRetainedSession(signOutsSeen: signOutsSeen)) {
          emit(
            SessionState(
              status: SessionStatus.signedOut,
              failure: const RelayFailure(RelayErrorCode.unauthorized),
              serverConfigured: true,
              credentialsNotCleared: _notClearedCredentials,
            ),
          );
          return;
        }
        emit(
          offline == null
              ? SessionState(
                  status: SessionStatus.restoreFailed,
                  failure: failure,
                  serverConfigured: state.serverConfigured,
                  credentialsUnsaved: _unsavedCredentials,
                  credentialsNotCleared: _notClearedCredentials,
                )
              : SessionState(
                  status: SessionStatus.signedIn,
                  identity: offline,
                  serverConfigured: true,
                  credentialsUnsaved: _unsavedCredentials,
                  credentialsNotCleared: _notClearedCredentials,
                ),
        );
      }
    } on TimeoutException {
      rethrow;
    } on Object {
      emit(
        SessionState(
          status: SessionStatus.restoreFailed,
          failure: const RelayFailure(RelayErrorCode.internal),
          serverConfigured: state.serverConfigured,
          credentialsUnsaved: _unsavedCredentials,
          credentialsNotCleared: _notClearedCredentials,
        ),
      );
    }
  }

  /// A failure the server or the network may get over: the restore is
  /// retried by the engine later, and the stored credential stays.
  static bool _isTransient(RelayErrorCode code) => switch (code) {
    RelayErrorCode.network ||
    RelayErrorCode.internal ||
    RelayErrorCode.rateLimited ||
    RelayErrorCode.unknown => true,
    _ => false,
  };

  /// The session the engine kept after a transient restore failure, when it
  /// is the stored one: the app opens on local chats offline, and the engine
  /// authenticates once the server is reachable (ADR-010, CE-043). Null when
  /// the engine holds no session or another one.
  Future<SessionIdentity?> _offlineIdentity(StoredSession stored) async {
    final SessionIdentity? held;
    try {
      held = await ref.read(authRepositoryProvider).signedInIdentity();
    } on Object {
      return null;
    }
    if (held == null ||
        held.userId != stored.userId ||
        held.deviceId != stored.deviceId) {
      return null;
    }
    return SessionIdentity(
      userId: held.userId,
      deviceId: held.deviceId,
      sessionId: held.sessionId,
      serverUrl: stored.serverUrl,
    );
  }

  static bool _isRejectedCredentials(RelayErrorCode code) => switch (code) {
    RelayErrorCode.unauthorized ||
    RelayErrorCode.tokenReused ||
    RelayErrorCode.invalidToken ||
    RelayErrorCode.notSignedIn ||
    RelayErrorCode.invalidInput => true,
    _ => false,
  };

  Future<bool> login({
    required String serverUrl,
    required String handle,
    required String password,
  }) async {
    final run = ++_restoreRun;
    state = state.copyWith(busy: true, clearFailure: true);
    final ending = _engineEnding;
    if (ending != null) {
      await ending;
      if (run != _restoreRun) return false;
    }
    final engine = ref.read(engineServiceProvider);
    final signOutsSeen = engine?.signOutCount ?? 0;
    try {
      await engine?.ensureStarted(serverUrl);
      if (run != _restoreRun) return false;
      final authRevision = engine?.sessionRevision ?? 0;
      final session =
          (await ref
                  .read(authRepositoryProvider)
                  .login(
                    serverUrl: serverUrl,
                    handle: handle,
                    password: password,
                    platform: _platformName,
                    deviceName: _deviceName,
                  ))
              .issuedBy(serverUrl);
      if (run != _restoreRun) return false;
      final store = ref.read(sessionStoreProvider);
      var committed = false;
      await _enqueueStorage(() async {
        if (run != _restoreRun) return;
        await _checkRevocation(engine, signOutsSeen);
        await store.writeServerUrl(serverUrl);
        final identity = await _persistSession(session, authRevision);
        await _checkRevocation(engine, signOutsSeen);
        if (run != _restoreRun) return;
        state = SessionState(
          status: SessionStatus.signedIn,
          identity: identity,
          interactive: true,
          serverConfigured: true,
          credentialsUnsaved: engine?.credentialsUnsaved ?? false,
          credentialsNotCleared: engine?.credentialsNotCleared ?? false,
        );
        _clearOwed = false;
        committed = true;
      });
      return committed;
    } on RelayFailure catch (failure) {
      if (run != _restoreRun) return false;
      state = SessionState(
        status: SessionStatus.signedOut,
        failure: failure,
        serverConfigured: state.serverConfigured,
        credentialsUnsaved: _unsavedCredentials,
        credentialsNotCleared: _notClearedCredentials,
      );
      return false;
    } on Object {
      if (run != _restoreRun) return false;
      state = SessionState(
        status: SessionStatus.signedOut,
        failure: const RelayFailure(RelayErrorCode.internal),
        serverConfigured: state.serverConfigured,
        credentialsUnsaved: _unsavedCredentials,
        credentialsNotCleared: _notClearedCredentials,
      );
      return false;
    } finally {
      if (run == _restoreRun && _clearOwed) {
        unawaited(_clearOwedSession(run));
      }
    }
  }

  Future<void> _queueClear(int run) async {
    final timer = Timer(clearNoticeLimit, () {
      if (ref.mounted &&
          run == _restoreRun &&
          state.status == SessionStatus.signedOut) {
        state = state.copyWith(credentialsNotCleared: true);
      }
    });
    _clearTimers.add(timer);
    try {
      await _enqueueStorage(() async {
        if (run != _restoreRun || !_clearOwed) return;
        final generation = _clearGeneration;
        await _clearSession();
        if (generation == _clearGeneration) _clearOwed = false;
        if (ref.mounted && state.status == SessionStatus.signedOut) {
          state = state.copyWith(credentialsNotCleared: false);
        }
      });
    } finally {
      timer.cancel();
      _clearTimers.remove(timer);
    }
  }

  Future<void> _clearOwedSession(int run) async {
    try {
      await _queueClear(run);
    } on Object catch (error) {
      debugPrint(
        'SessionController.logout: clearSession failed (${error.runtimeType})',
      );
      // Nobody waits for this, so the controller can be gone by now.
      if (ref.mounted && run == _restoreRun) {
        state = state.copyWith(credentialsNotCleared: true);
      }
    }
  }

  /// A revocation can land while a successful auth result waits for storage.
  /// Re-query the engine so an old sign-out cannot reject a successor login.
  Future<void> _checkRevocation(EngineService? engine, int signOutsSeen) async {
    if (engine == null || engine.signOutCount == signOutsSeen) return;
    final identity = await ref.read(authRepositoryProvider).signedInIdentity();
    if (identity == null) {
      throw const RelayFailure(RelayErrorCode.unauthorized);
    }
  }

  /// Deletes the account and returns whether the server confirmed it. The
  /// engine's sign-out is shown at once, also before the answer is here; a
  /// confirmed deletion then replaces its reason.
  Future<bool> deleteAccount(String password) async {
    final identity = state.identity;
    final run = _restoreRun;
    final deleted = await ref
        .read(authRepositoryProvider)
        .deleteAccount(password);
    if (!deleted || !ref.mounted) return deleted;
    if (state.identity == identity) {
      await logout(accountDeleted: true);
    } else if (state.status == SessionStatus.signedOut &&
        _restoreRun == run + 1) {
      // Only that sign-out happened since: no later login or restore.
      state = SessionState(
        status: SessionStatus.signedOut,
        accountDeleted: true,
        serverConfigured: state.serverConfigured,
        credentialsNotCleared: state.credentialsNotCleared,
      );
    }
    return deleted;
  }

  /// Revokes this device on the server, then always ends the session on this
  /// device: secure storage is cleared and the app leaves the signed-in UI
  /// even when the revoke fails. The engine signs itself out before it
  /// revokes. If it still holds a session, the call never reached it, so it is
  /// asked again without the server address: only its own sign-out removes the
  /// drafts (ADR-061). If that fails too, it is restarted so its in-memory
  /// credentials and sync driver are gone (ADR-017, CE-043, UIA-033).
  /// [accountDeleted] shows the deletion confirmation after sign-out.
  Future<void> logout({bool accountDeleted = false}) async {
    final run = ++_restoreRun;
    _logoutRun = run;
    _signOutRun = run;
    if (state.status == SessionStatus.restoreFailed) {
      // Turns off both buttons of that screen.
      state = state.copyWith(busy: true);
    }
    try {
      final store = ref.read(sessionStoreProvider);
      final engine = ref.read(engineServiceProvider);
      _clearOwed = true;
      _clearGeneration += 1;
      // Best-effort lookup: a secure-store read failure must not abort
      // local clearing, leaving the stored session untouched.
      var sessionId = state.identity?.sessionId;
      var sessionUnreadable = false;
      if (sessionId == null) {
        try {
          sessionId = (await store.readSession().timeout(restoreTimeout))
              ?.sessionId;
        } on Object catch (error) {
          sessionUnreadable = true;
          debugPrint(
            'SessionController.logout: readSession failed (${error.runtimeType})',
          );
        }
      }
      // An unreadable session may still be open in the engine.
      var revoked = sessionId == null && !sessionUnreadable;
      if (sessionId != null) {
        String? serverUrl;
        try {
          serverUrl =
              await store.readServerUrl().timeout(restoreTimeout) ??
              SecureSessionStore.defaultServerUrl;
        } on Object catch (error) {
          serverUrl = null;
          debugPrint(
            'SessionController.logout: readServerUrl failed (${error.runtimeType})',
          );
        }
        // The reads can be slow. A later sign-out ends the session itself, and
        // after a sign-in this one would end the wrong session. A restore can't
        // get in between.
        if (run != _restoreRun) return;
        if (serverUrl != null && serverUrl.isNotEmpty) {
          try {
            final report = Completer<void>();
            final subscription = engine?.signedOutStream.listen((_) {
              if (run == _restoreRun && !report.isCompleted) report.complete();
            });
            try {
              final call = ref
                  .read(authRepositoryProvider)
                  .logout(serverUrl: serverUrl, sessionId: sessionId);
              final local = await Future.any([
                call.then((_) => true),
                report.future.then((_) => false),
              ]).timeout(localSignOutLimit);
              if (!local) await call.timeout(signOutAnswerLimit);
              revoked = true;
            } finally {
              unawaited(subscription?.cancel());
            }
          } on Object {
            // Local sign-out proceeds even when the server is unreachable.
          }
        }
      }
      if (run != _restoreRun) return;
      if (!revoked) {
        await (_engineEnding ??= _endEngineSession(
          engine,
          sessionId,
        ).whenComplete(() => _engineEnding = null));
      }
      var credentialsNotCleared = false;
      if (run != _restoreRun) return;
      // Local/UI sign-out never waits behind a platform credential write.
      // A retry may have started the engine and then failed to restore, so
      // the engine is asked for the server too.
      state = SessionState(
        status: SessionStatus.signedOut,
        accountDeleted: accountDeleted,
        serverConfigured:
            state.serverConfigured || (engine?.serverConfigured ?? false),
        credentialsNotCleared: state.credentialsNotCleared,
      );
      _logoutRun = null;
      try {
        await _queueClear(run);
      } on Object catch (error) {
        // Keep main's behavior after a failed clear; the notice tells the user.
        if (run == _restoreRun) _clearOwed = false;
        credentialsNotCleared = true;
        debugPrint(
          'SessionController.logout: clearSession failed (${error.runtimeType})',
        );
      }
      if (!ref.mounted || run != _restoreRun) return;
      state = SessionState(
        status: SessionStatus.signedOut,
        accountDeleted: accountDeleted,
        serverConfigured: state.serverConfigured,
        credentialsNotCleared: credentialsNotCleared,
      );
    } finally {
      if (_logoutRun == run) _logoutRun = null;
      if (_signOutRun == run) _signOutRun = null;
      // Only an unexpected error gets here with `busy` still set: the screen
      // must offer both buttons again. After a sign-in took over, `busy` is its.
      if (run == _restoreRun && ref.mounted && state.busy) {
        state = state.copyWith(busy: false);
      }
    }
  }

  /// Lets the engine end its own session, or clears storage before stopping it
  /// after [engineSignOutLimit] and up to [restoreTimeout] more. Never throws.
  ///
  /// The engine tells the server afterwards. Nobody waits for that here, but the
  /// engine takes the next sign-in only after it: at most 30 s, three requests
  /// (revoke, refresh, revoke) with the HTTP client's limit of 10 s each.
  ///
  /// A call still open at the limit can't reach the next session: the call is
  /// with the engine when it returns its future, and the stop ends it.
  ///
  /// [meant] is the session to end when the engine can't say which one it holds.
  Future<void> _endEngineSession(EngineService? engine, String? meant) async {
    final answered = Completer<void>();
    void answer() {
      if (!answered.isCompleted) answered.complete();
    }

    var inTime = true;
    Future<bool> signOut() async {
      var sessionId = meant;
      try {
        final held = await ref.read(authRepositoryProvider).signedInIdentity();
        if (held == null) return true;
        sessionId = held.sessionId;
      } on Object {
        // It is treated as still signed in.
      }
      // No wait between this check and the call.
      if (!inTime || sessionId == null) return false;
      unawaited(
        ref
            .read(authRepositoryProvider)
            .signOutRunningEngine(sessionId: sessionId)
            .then((_) => answer(), onError: (Object _) => answer()),
      );
      await answered.future;
      return !await _engineHoldsSession();
    }

    final signedOut = engine?.signedOutStream.listen((_) => answer());
    try {
      if (await signOut().timeout(engineSignOutLimit)) return;
    } on Object catch (error) {
      // Out of time, or the call itself failed: the engine is stopped below.
      debugPrint(
        'SessionController.logout: the engine did not sign out '
        '(${error.runtimeType})',
      );
    } finally {
      inTime = false;
      answer();
      unawaited(signedOut?.cancel());
    }
    try {
      // Clear before a stuck stop, and again later for any late engine write.
      await _enqueueStorage(() async {
        if (_signOutRun != null && _signOutRun == _restoreRun) {
          await _clearSession();
        }
      }).timeout(restoreTimeout);
    } on Object catch (error) {
      debugPrint(
        'SessionController.logout: early clearSession failed (${error.runtimeType})',
      );
    }
    try {
      await engine?.endLocalSession();
    } on Object catch (error) {
      debugPrint(
        'SessionController.logout: endLocalSession failed (${error.runtimeType})',
      );
    }
  }

  /// Whether the engine still holds a session after a failed revoke. The
  /// engine signs out locally before it revokes, so this is normally false;
  /// when it can't be read, the engine is treated as still signed in.
  Future<bool> _engineHoldsSession() async {
    try {
      return await ref.read(authRepositoryProvider).signedInIdentity() != null;
    } on Object {
      return true;
    }
  }

  String get _platformName =>
      defaultTargetPlatform == TargetPlatform.iOS ? 'ios' : 'android';

  String get _deviceName => defaultTargetPlatform == TargetPlatform.iOS
      ? 'Relay iOS'
      : 'Relay Android';
}
