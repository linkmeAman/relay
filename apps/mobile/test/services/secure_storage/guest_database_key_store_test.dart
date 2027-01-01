import 'dart:io';

import 'package:flutter_test/flutter_test.dart';
import 'package:relay/services/secure_storage/database_key_store.dart';
import 'package:relay/services/secure_storage/guest_database_key_store.dart';
import 'package:relay/services/secure_storage/secure_key_value_store.dart';
import 'package:relay/services/secure_storage/session_store.dart';

class Storage implements SecureKeyValueStore {
  final values = <String, String>{};
  int writes = 0;
  @override
  Future<String?> read(String key) async => values[key];
  @override
  Future<void> write(String key, String value) async {
    writes++;
    values[key] = value;
  }

  @override
  Future<void> delete(String key) async {
    values.remove(key);
  }
}

void main() {
  test('guest key is made once and session clearing leaves it alone', () async {
    final dir = await Directory.systemTemp.createTemp();
    addTearDown(() => dir.delete(recursive: true));
    final storage = Storage();
    final keys = GuestDatabaseKeyStore(storage, dir.path);
    final first = await keys.readOrCreate();
    expect(await keys.readOrCreate(), first);
    expect(storage.writes, 1);
    await SecureSessionStore(storage).clearSession();
    final accountKeys = SecureDatabaseKeyStore(storage);
    await accountKeys.readOrCreate();
    await accountKeys.delete();
    expect(await keys.readOrCreate(), first);
    expect(storage.values.containsKey('relay.guest_db_key.v1'), isTrue);
  });

  test(
    'broken or absent key with existing database is never replaced',
    () async {
      final dir = await Directory.systemTemp.createTemp();
      addTearDown(() => dir.delete(recursive: true));
      final storage = Storage();
      await File('${dir.path}/campfire-guest.db').writeAsString('existing');
      final keys = GuestDatabaseKeyStore(storage, dir.path);
      await expectLater(
        keys.readOrCreate(),
        throwsA(isA<DatabaseKeyCorrupted>()),
      );
      storage.values['relay.guest_db_key.v1'] = 'broken';
      await expectLater(
        keys.readOrCreate(),
        throwsA(isA<DatabaseKeyCorrupted>()),
      );
      expect(storage.writes, 0);
    },
  );
}
