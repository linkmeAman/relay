import 'dart:convert';

import 'package:flutter_riverpod/flutter_riverpod.dart';

import 'secure_key_value_store.dart';

/// Session material handed to Dart only so it can be written to secure storage.
/// Access tokens stay in the Rust engine (CE-042, UID-044).
class StoredSession {
  const StoredSession({
    required this.userId,
    required this.deviceId,
    required this.sessionId,
    required this.refreshToken,
  });

  factory StoredSession.fromJson(Map<String, Object?> json) {
    return StoredSession(
      userId: json['user_id']! as String,
      deviceId: json['device_id']! as String,
      sessionId: json['session_id']! as String,
      refreshToken: json['refresh_token']! as String,
    );
  }

  final String userId;
  final String deviceId;
  final String sessionId;
  final String refreshToken;

  Map<String, Object?> toJson() => {
        'user_id': userId,
        'device_id': deviceId,
        'session_id': sessionId,
        'refresh_token': refreshToken,
      };

  /// Never prints the refresh token (SEC-001, UID-044).
  @override
  String toString() => 'StoredSession(userId: $userId, deviceId: $deviceId, '
      'sessionId: $sessionId, refreshToken: [redacted])';

  @override
  bool operator ==(Object other) =>
      other is StoredSession &&
      other.userId == userId &&
      other.deviceId == deviceId &&
      other.sessionId == sessionId &&
      other.refreshToken == refreshToken;

  @override
  int get hashCode => Object.hash(userId, deviceId, sessionId, refreshToken);
}

abstract class SessionStore {
  Future<String?> readServerUrl();

  Future<void> writeServerUrl(String serverUrl);

  Future<StoredSession?> readSession();

  Future<void> writeSession(StoredSession session);

  Future<void> clearSession();
}

class SecureSessionStore implements SessionStore {
  SecureSessionStore(this._storage);

  static const String defaultServerUrl = 'http://127.0.0.1:8080';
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
      return StoredSession.fromJson(
        jsonDecode(raw) as Map<String, Object?>,
      );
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
