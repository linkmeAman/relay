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

  bool _loggingOut = false;

  /// Bumped by each [restore] and by its timeout, so a late result never
  /// overwrites a newer state.
  int _restoreRun = 0;

  @override
  SessionState build() {
    final engine = ref.watch(engineServiceProvider);
    if (engine != null) {
      final sub = engine.signedOutStream.listen((_) {
        if (!_loggingOut && state.status == SessionStatus.signedIn) {
          _restoreRun += 1;
          state = const SessionState(
            status: SessionStatus.signedOut,
            failure: RelayFailure(RelayErrorCode.unauthorized),
          );
        }
      });
      ref.onDispose(sub.cancel);
    }
    return SessionState(
      status: SessionStatus.unknown,
      serverConfigured: engine?.serverConfigured ?? true,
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
    await store.writeServerUrl(trimmed);
    state = state.copyWith(serverConfigured: true);
    return ServerSaveResult.saved;
  }

  /// Reads the stored session and refreshes it on app start (CONTEXT §13b).
  /// Rejected credentials clear storage and return to login; transient errors
  /// retain the stored session and expose retry UI.
  ///
  /// After [restoreTimeout] the session becomes `restoreFailed` with
  /// `network`; a stale result cannot change storage or state.
  Future<void> restore() async {
    final run = ++_restoreRun;
    try {
      await _restore(run).timeout(restoreTimeout);
    } on TimeoutException {
      if (run != _restoreRun) return;
      _restoreRun += 1;
      state = const SessionState(
        status: SessionStatus.restoreFailed,
        failure: RelayFailure(RelayErrorCode.network),
      );
    }
  }

  Future<void> _restore(int run) async {
    void emit(SessionState next) {
      if (run == _restoreRun) state = next;
    }

    final store = ref.read(sessionStoreProvider);
    StoredSession? stored;
    try {
      stored = await store.readSession();
    } on Object {
      stored = null;
    }
    if (run != _restoreRun) return;
    if (stored == null) {
      emit(state.copyWith(status: SessionStatus.signedOut));
      return;
    }
    emit(state.copyWith(busy: true, clearFailure: true));
    final serverUrl =
        await store.readServerUrl() ?? SecureSessionStore.defaultServerUrl;
    if (run != _restoreRun) return;
    if (serverUrl.isEmpty) {
      // No server is configured: sign out and let Welcome ask for one
      // (`ADR-033` §2).
      await store.clearSession();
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
      await store.clearSession();
      emit(const SessionState(status: SessionStatus.signedOut));
      return;
    }
    try {
      final rotated =
          (await ref
                  .read(authRepositoryProvider)
                  .restore(serverUrl: serverUrl, session: stored))
              .issuedBy(serverUrl);
      if (run != _restoreRun) return;
      await store.writeSession(rotated);
      emit(SessionState(status: SessionStatus.signedIn, session: rotated));
    } on RelayFailure catch (failure) {
      if (run != _restoreRun) return;
      if (_isRejectedCredentials(failure.code)) {
        await store.clearSession();
        emit(SessionState(status: SessionStatus.signedOut, failure: failure));
      } else {
        emit(
          SessionState(status: SessionStatus.restoreFailed, failure: failure),
        );
      }
    } on Object {
      emit(
        const SessionState(
          status: SessionStatus.restoreFailed,
          failure: RelayFailure(RelayErrorCode.internal),
        ),
      );
    }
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
    _restoreRun += 1;
    state = state.copyWith(busy: true, clearFailure: true);
    try {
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
      final store = ref.read(sessionStoreProvider);
      await store.writeServerUrl(serverUrl);
      await store.writeSession(session);
      state = SessionState(status: SessionStatus.signedIn, session: session);
      return true;
    } on RelayFailure catch (failure) {
      state = SessionState(status: SessionStatus.signedOut, failure: failure);
      return false;
    } on Object {
      state = const SessionState(
        status: SessionStatus.signedOut,
        failure: RelayFailure(RelayErrorCode.internal),
      );
      return false;
    }
  }

  /// Revokes this device on the server, then always clears local storage.
  Future<void> logout() async {
    _restoreRun += 1;
    _loggingOut = true;
    try {
      final store = ref.read(sessionStoreProvider);
      final session = state.session ?? await store.readSession();
      if (session != null) {
        final serverUrl =
            await store.readServerUrl() ?? SecureSessionStore.defaultServerUrl;
        try {
          await ref
              .read(authRepositoryProvider)
              .logout(serverUrl: serverUrl, session: session);
        } on Object {
          // Local sign-out proceeds even when the server is unreachable.
        }
      }
      await store.clearSession();
      state = const SessionState(status: SessionStatus.signedOut);
    } finally {
      _loggingOut = false;
    }
  }

  String get _platformName =>
      defaultTargetPlatform == TargetPlatform.iOS ? 'ios' : 'android';

  String get _deviceName => defaultTargetPlatform == TargetPlatform.iOS
      ? 'Relay iOS'
      : 'Relay Android';
}
