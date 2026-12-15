import 'dart:convert';

import 'package:flutter/foundation.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';

import 'secure_key_value_store.dart';

/// Who is signed in, on which device and server, with no credential in it:
/// the only session data app and UI state may hold (UID-044, CE-042,
/// SEC-027). The refresh token stays in [StoredSession], which only the
/// secure-storage service and the engine boundary handle.
@immutable
class SessionIdentity {
  const SessionIdentity({
    required this.userId,
    required this.deviceId,
    required this.sessionId,
    this.serverUrl,
  });

  final String userId;
  final String deviceId;
  final String sessionId;

  /// The origin that issued the session (`ADR-033` §2).
  final String? serverUrl;

  @override
  String toString() =>
      'SessionIdentity(userId: $userId, deviceId: $deviceId, '
      'sessionId: $sessionId, serverUrl: $serverUrl)';

  @override
  bool operator ==(Object other) =>
      other is SessionIdentity &&
      other.userId == userId &&
      other.deviceId == deviceId &&
      other.sessionId == sessionId &&
      other.serverUrl == serverUrl;

  @override
  int get hashCode => Object.hash(userId, deviceId, sessionId, serverUrl);
}

/// Session material handed to Dart only so it can be written to secure storage.
/// Access tokens stay in the Rust engine (CE-042, UID-044). Only the
/// secure-storage service and the engine boundary hold it; app state keeps
/// its credential-free [identity].
class StoredSession {
  const StoredSession({
    required this.userId,
    required this.deviceId,
    required this.sessionId,
    required this.refreshToken,
    this.serverUrl,
  });

  factory StoredSession.fromJson(Map<String, Object?> json) {
    return StoredSession(
      userId: json['user_id']! as String,
      deviceId: json['device_id']! as String,
      sessionId: json['session_id']! as String,
      refreshToken: json['refresh_token']! as String,
      serverUrl: json['server_url'] as String?,
    );
  }

  final String userId;
  final String deviceId;
  final String sessionId;
  final String refreshToken;

  /// The origin that issued this session; null until the engine attributes it,
  /// which a session stored before ADR-033 never carries (`ADR-033` §2).
  final String? serverUrl;

  /// The credential-free part app state may keep (UID-044).
  SessionIdentity get identity => SessionIdentity(
    userId: userId,
    deviceId: deviceId,
    sessionId: sessionId,
    serverUrl: serverUrl,
  );

  /// The same session, attributed to the server that issued it.
  StoredSession issuedBy(String serverUrl) => StoredSession(
    userId: userId,
    deviceId: deviceId,
    sessionId: sessionId,
    refreshToken: refreshToken,
    serverUrl: serverUrl,
  );

  /// `server_url` only exists once the engine has attributed the session.
  Map<String, Object?> toJson() => {
    'user_id': userId,
    'device_id': deviceId,
    'session_id': sessionId,
    'refresh_token': refreshToken,
    if (serverUrl != null) 'server_url': serverUrl,
  };

  /// Never prints the refresh token (SEC-001, UID-044).
  @override
  String toString() =>
      'StoredSession(userId: $userId, deviceId: $deviceId, '
      'sessionId: $sessionId, refreshToken: [redacted])';

  @override
  bool operator ==(Object other) =>
      other is StoredSession &&
      other.userId == userId &&
      other.deviceId == deviceId &&
      other.sessionId == sessionId &&
      other.refreshToken == refreshToken &&
      other.serverUrl == serverUrl;

  @override
  int get hashCode =>
      Object.hash(userId, deviceId, sessionId, refreshToken, serverUrl);
}

abstract class SessionStore {
  Future<String?> readServerUrl();

  Future<void> writeServerUrl(String serverUrl);

  Future<StoredSession?> readSession();

  Future<void> writeSession(StoredSession session);

  Future<void> clearSession();
}

/// Tests set this to act as a release build, which `flutter test` never is
/// (`ADR-033` §2, design/13 §3).
@visibleForTesting
String? debugDefaultServerUrlOverride;

class SecureSessionStore implements SessionStore {
  SecureSessionStore(this._storage);

  /// Debug builds keep the loopback dev server; release builds carry whatever
  /// `--dart-define=RELAY_DEFAULT_SERVER_URL` sets, which may be empty
  /// (`ADR-033` §2).
  static String get defaultServerUrl =>
      debugDefaultServerUrlOverride ??
      (kDebugMode
          ? 'http://127.0.0.1:8080'
          : const String.fromEnvironment('RELAY_DEFAULT_SERVER_URL'));
  static const String _serverUrlKey = 'relay.server_url';
  static const String _sessionKey = 'relay.session';

  final SecureKeyValueStore _storage;

  @override
  Future<String?> readServerUrl() => _storage.read(_serverUrlKey);

  @override
  Future<void> writeServerUrl(String serverUrl) =>
      _storage.write(_serverUrlKey, serverUrl);

  @override
  Future<StoredSession?> readSession() async {
    final raw = await _storage.read(_sessionKey);
    if (raw == null) return null;
    try {
      final session = StoredSession.fromJson(
        jsonDecode(raw) as Map<String, Object?>,
      );
      if (session.serverUrl == null) {
        // A session stored before the issuer was recorded can't be proven to
        // belong to any server, so it is cleared and the user signs in again
        // (`ADR-033` §2); never assume the saved URL issued it.
        await _storage.delete(_sessionKey);
        return null;
      }
      return session;
    } on Object {
      // A corrupt entry must not brick startup; drop it and sign out.
      await _storage.delete(_sessionKey);
      return null;
    }
  }

  @override
  Future<void> writeSession(StoredSession session) =>
      _storage.write(_sessionKey, jsonEncode(session.toJson()));

  @override
  Future<void> clearSession() => _storage.delete(_sessionKey);
}

final secureKeyValueStoreProvider = Provider<SecureKeyValueStore>(
  (ref) => FlutterSecureKeyValueStore(),
);

final sessionStoreProvider = Provider<SessionStore>(
  (ref) => SecureSessionStore(ref.watch(secureKeyValueStoreProvider)),
);
