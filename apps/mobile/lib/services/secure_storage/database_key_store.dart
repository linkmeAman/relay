import 'dart:convert';
import 'dart:math';
import 'dart:typed_data';

import 'package:flutter_riverpod/flutter_riverpod.dart';

import 'secure_key_value_store.dart';
import 'session_store.dart';

/// Thrown when an existing SQLCipher key in secure storage cannot be decoded
/// or does not decode to 32 bytes.
///
/// Callers must not silently replace a corrupted entry because doing so would
/// permanently lock out an existing encrypted database.
class DatabaseKeyCorrupted implements Exception {
  const DatabaseKeyCorrupted([
    this.message = 'Stored database key is corrupted.',
  ]);

  final String message;

  @override
  String toString() => 'DatabaseKeyCorrupted: $message';
}

/// Platform boundary for the SQLCipher database key (CE-020, UIA-036, UID-044).
abstract class DatabaseKeyStore {
  Future<Uint8List> readOrCreate();

  Future<void> delete();
}

/// Persists a single 32-byte SQLCipher key in [SecureKeyValueStore] encoded as
/// unpadded base64url under `relay.db_key.v1` (CE-020, UID-044).
class SecureDatabaseKeyStore implements DatabaseKeyStore {
  SecureDatabaseKeyStore(
    this._store, {
    Random? random,
    this._storageKey = 'relay.db_key.v1',
    this._databaseExists,
  }) : _random = random ?? Random.secure();

  final String _storageKey;

  /// Without a key, an existing database is an error: a new key could never read it.
  final Future<bool> Function()? _databaseExists;
  static const int _keyLengthBytes = 32;
  static final RegExp _unpaddedBase64UrlPattern = RegExp(r'^[A-Za-z0-9_-]+$');

  final SecureKeyValueStore _store;
  final Random _random;

  Future<Uint8List>? _inFlight;
  Uint8List? _cachedKey;
  int _generation = 0;

  @override
  Future<Uint8List> readOrCreate() async {
    final cached = _cachedKey;
    if (cached != null) {
      return Uint8List.fromList(cached);
    }

    var future = _inFlight;
    if (future == null) {
      final generation = _generation;
      future = _loadOrCreate(generation).whenComplete(() {
        if (generation == _generation) {
          _inFlight = null;
        }
      });
      _inFlight = future;
    }

    final key = await future;
    return Uint8List.fromList(key);
  }

  Future<Uint8List> _loadOrCreate(int generation) async {
    final raw = await _store.read(_storageKey);
    final Uint8List key;
    if (raw != null) {
      key = _decodeKey(raw);
    } else {
      if (await _databaseExists?.call() ?? false) {
        throw const DatabaseKeyCorrupted();
      }
      key = Uint8List(_keyLengthBytes);
      for (var i = 0; i < _keyLengthBytes; i += 1) {
        key[i] = _random.nextInt(256);
      }
      await _store.write(_storageKey, _encodeKey(key));
    }

    if (generation == _generation) {
      _cachedKey = key;
    }
    return key;
  }

  @override
  Future<void> delete() async {
    _generation += 1;
    _cachedKey = null;
    _inFlight = null;
    await _store.delete(_storageKey);
  }

  static String _encodeKey(Uint8List key) =>
      base64UrlEncode(key).replaceAll('=', '');

  static Uint8List _decodeKey(String raw) {
    if (!_unpaddedBase64UrlPattern.hasMatch(raw)) {
      throw const DatabaseKeyCorrupted();
    }
    final Uint8List decoded;
    try {
      decoded = base64Url.decode(base64Url.normalize(raw));
    } on FormatException {
      throw const DatabaseKeyCorrupted();
    }
    if (decoded.length != _keyLengthBytes) {
      throw const DatabaseKeyCorrupted();
    }
    return decoded;
  }
}

final databaseKeyStoreProvider = Provider<DatabaseKeyStore>(
  (ref) => SecureDatabaseKeyStore(ref.watch(secureKeyValueStoreProvider)),
);
