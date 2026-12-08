import 'package:flutter/foundation.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';

import '../../../core/errors/relay_failure.dart';
import '../../../services/secure_storage/session_store.dart';
import '../data/auth_repository.dart';
import 'session_state.dart';

final sessionControllerProvider =
    NotifierProvider<SessionController, SessionState>(SessionController.new);

/// Owns restore-on-start, login and logout (UIA-033 redirect guard source).
class SessionController extends Notifier<SessionState> {
  static const String defaultServerUrl = SecureSessionStore.defaultServerUrl;

  @override
  SessionState build() => const SessionState(status: SessionStatus.unknown);

  Future<String> savedServerUrl() async =>
      await ref.read(sessionStoreProvider).readServerUrl() ?? defaultServerUrl;

  /// Reads the stored session and refreshes it on app start (CONTEXT §13b).
  Future<void> restore() async {
    final store = ref.read(sessionStoreProvider);
    StoredSession? stored;
    try {
      stored = await store.readSession();
    } on Object {
      stored = null;
    }
    if (stored == null) {
      state = const SessionState(status: SessionStatus.signedOut);
      return;
    }
    final serverUrl =
        await store.readServerUrl() ?? SecureSessionStore.defaultServerUrl;
    try {
      final rotated = await ref
          .read(authRepositoryProvider)
          .restore(serverUrl: serverUrl, session: stored);
      await store.writeSession(rotated);
      state = SessionState(status: SessionStatus.signedIn, session: rotated);
    } on Object {
      await store.clearSession();
      state = const SessionState(status: SessionStatus.signedOut);
    }
  }

  Future<bool> login({
    required String serverUrl,
    required String handle,
    required String password,
  }) async {
    state = state.copyWith(busy: true, clearFailure: true);
    try {
      final session = await ref
          .read(authRepositoryProvider)
          .login(
            serverUrl: serverUrl,
            handle: handle,
            password: password,
            platform: _platformName,
            deviceName: _deviceName,
          );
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
    final session = state.session;
    final store = ref.read(sessionStoreProvider);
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
  }

  String get _platformName =>
      defaultTargetPlatform == TargetPlatform.iOS ? 'ios' : 'android';

  String get _deviceName => defaultTargetPlatform == TargetPlatform.iOS
      ? 'Relay iOS'
      : 'Relay Android';
}
