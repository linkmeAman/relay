import 'package:flutter_test/flutter_test.dart';
import 'package:relay/services/secure_storage/secure_key_value_store.dart';
import 'package:relay/services/secure_storage/session_store.dart';

class FakeKeyValueStore implements SecureKeyValueStore {
  final Map<String, String> values = {};

  @override
  Future<String?> read(String key) async => values[key];

  @override
  Future<void> write(String key, String value) async => values[key] = value;

  @override
  Future<void> delete(String key) async => values.remove(key);
}

void main() {
  test('round-trips a session and the server url', () async {
    final store = SecureSessionStore(FakeKeyValueStore());
    const session = StoredSession(
      userId: 'user-1',
      deviceId: 'device-1',
      sessionId: 'session-1',
      refreshToken: 'super-secret-refresh-token',
      serverUrl: 'http://127.0.0.1:8080',
    );

    await store.writeSession(session);
    await store.writeServerUrl('http://127.0.0.1:8080');

    final restored = await store.readSession();
    expect(restored, session);
    expect(restored?.serverUrl, 'http://127.0.0.1:8080');
    expect(await store.readServerUrl(), 'http://127.0.0.1:8080');

    await store.clearSession();
    expect(await store.readSession(), isNull);
  });

  test('drops a session stored before the issuer was recorded', () async {
    final keyValue = FakeKeyValueStore();
    keyValue.values['relay.session'] =
        '{"user_id":"user-1","device_id":"device-1",'
        '"session_id":"session-1","refresh_token":"super-secret"}';
    final store = SecureSessionStore(keyValue);

    // A session with no known issuer can never be proven to belong to the
    // saved server, so it is cleared and the user signs in again
    // (`ADR-033` §2).
    expect(await store.readSession(), isNull);
    expect(keyValue.values.containsKey('relay.session'), isFalse);
  });

  test('toString never prints the refresh token', () {
    const session = StoredSession(
      userId: 'user-1',
      deviceId: 'device-1',
      sessionId: 'session-1',
      refreshToken: 'super-secret-refresh-token',
    );

    expect(session.toString(), isNot(contains('super-secret-refresh-token')));
    expect(session.toString(), contains('redacted'));
  });

  test('drops a session stored without its issuer', () async {
    final keyValue = FakeKeyValueStore();
    keyValue.values['relay.session'] =
        '{"user_id":"user-1","device_id":"device-1",'
        '"session_id":"session-1","refresh_token":"secret"}';
    final store = SecureSessionStore(keyValue);

    expect(await store.readSession(), isNull);
    expect(keyValue.values.containsKey('relay.session'), isFalse);
  });

  test('drops a corrupt stored entry instead of throwing', () async {
    final keyValue = FakeKeyValueStore();
    keyValue.values['relay.session'] = 'not json';
    final store = SecureSessionStore(keyValue);

    expect(await store.readSession(), isNull);
    expect(keyValue.values.containsKey('relay.session'), isFalse);
  });
}
