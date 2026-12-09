import 'dart:convert';
import 'dart:math';
import 'dart:typed_data';

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:relay/services/secure_storage/database_key_store.dart';
import 'package:relay/services/secure_storage/secure_key_value_store.dart';
import 'package:relay/services/secure_storage/session_store.dart';

class _FakeKeyValueStore implements SecureKeyValueStore {
  final Map<String, String> values = {};

  @override
  Future<String?> read(String key) async => values[key];

  @override
  Future<void> write(String key, String value) async => values[key] = value;

  @override
  Future<void> delete(String key) async => values.remove(key);
}

class _SequentialRandom implements Random {
  _SequentialRandom([this._next = 0]);

  int _next;

  @override
  int nextInt(int max) {
    final value = _next % max;
    _next += 1;
    return value;
  }

  @override
  double nextDouble() => throw UnimplementedError();

  @override
  bool nextBool() => throw UnimplementedError();
}

void main() {
  const storageKey = 'relay.db_key.v1';

  test(
    'first call creates and persists 32 bytes as unpadded base64url',
    () async {
      final keyValue = _FakeKeyValueStore();
      final store = SecureDatabaseKeyStore(
        keyValue,
        random: _SequentialRandom(1),
      );

      final key = await store.readOrCreate();

      expect(key, hasLength(32));
      expect(key, Uint8List.fromList(List<int>.generate(32, (i) => i + 1)));

      final stored = keyValue.values[storageKey];
      expect(stored, isNotNull);
      expect(stored, isNot(contains('=')));
      expect(stored, base64UrlEncode(key).replaceAll('=', ''));
    },
  );

  test(
    'second call returns the same bytes without overwriting storage',
    () async {
      final keyValue = _FakeKeyValueStore();
      final store = SecureDatabaseKeyStore(keyValue, random: Random(7));

      final first = await store.readOrCreate();
      final storedAfterFirst = keyValue.values[storageKey];
      final second = await store.readOrCreate();

      expect(second, equals(first));
      expect(keyValue.values[storageKey], storedAfterFirst);
    },
  );

  test('two stores over the same backing return the same key', () async {
    final keyValue = _FakeKeyValueStore();
    final storeA = SecureDatabaseKeyStore(
      keyValue,
      random: _SequentialRandom(10),
    );
    final storeB = SecureDatabaseKeyStore(
      keyValue,
      random: _SequentialRandom(99),
    );

    final keyA = await storeA.readOrCreate();
    final keyB = await storeB.readOrCreate();

    expect(keyB, equals(keyA));
  });

  test('wrong-length or garbage data throws DatabaseKeyCorrupted and leaves storage unchanged', () async {
    final invalidValues = <String>[
      '',
      'not-valid-base64!',
      '====',
      base64UrlEncode(List<int>.filled(16, 42)).replaceAll('=', ''),
      base64UrlEncode(List<int>.filled(33, 42)).replaceAll('=', ''),
      'a+b/c',
    ];

    for (final invalid in invalidValues) {
      final keyValue = _FakeKeyValueStore()..values[storageKey] = invalid;
      final store = SecureDatabaseKeyStore(
        keyValue,
        random: _SequentialRandom(),
      );

      await expectLater(
        store.readOrCreate(),
        throwsA(isA<DatabaseKeyCorrupted>()),
      );
      expect(keyValue.values[storageKey], invalid);
    }
  });

  test('delete removes the stored key', () async {
    final keyValue = _FakeKeyValueStore();
    final store = SecureDatabaseKeyStore(keyValue, random: Random(11));

    await store.readOrCreate();
    expect(keyValue.values.containsKey(storageKey), isTrue);

    await store.delete();
    expect(keyValue.values.containsKey(storageKey), isFalse);
  });

  test(
    'databaseKeyStoreProvider builds over secureKeyValueStoreProvider',
    () async {
      final keyValue = _FakeKeyValueStore();
      final container = ProviderContainer(
        overrides: [secureKeyValueStoreProvider.overrideWithValue(keyValue)],
      );
      addTearDown(container.dispose);

      final store = container.read(databaseKeyStoreProvider);
      final first = await store.readOrCreate();
      final second = await store.readOrCreate();

      expect(first, hasLength(32));
      expect(second, equals(first));
      expect(keyValue.values.containsKey(storageKey), isTrue);
    },
  );
}
