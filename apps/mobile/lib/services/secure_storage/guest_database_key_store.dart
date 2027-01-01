import 'dart:io';
import 'dart:math';
import 'dart:typed_data';

import 'database_key_store.dart';
import 'secure_key_value_store.dart';

/// A separate key which is never replaced while its database exists.
class GuestDatabaseKeyStore implements DatabaseKeyStore {
  GuestDatabaseKeyStore(this._storage, this._directory, {this._random});

  static const String _storageKey = 'relay.guest_db_key.v1';

  final SecureKeyValueStore _storage;
  final String _directory;
  final Random? _random;
  late final SecureDatabaseKeyStore _keys = SecureDatabaseKeyStore(
    _storage,
    random: _random,
    storageKey: _storageKey,
    databaseExists: _databaseExists,
  );

  Future<bool> _databaseExists() =>
      File('$_directory/campfire-guest.db').exists();

  /// Whether the guest store was ever opened here: there is a key or a
  /// database. That alone does not mean that somebody played.
  Future<bool> isUsed() async =>
      await _storage.read(_storageKey) != null || await _databaseExists();

  @override
  Future<Uint8List> readOrCreate() => _keys.readOrCreate();

  @override
  Future<void> delete() => _keys.delete();
}
