import 'dart:async';

import 'package:flutter_test/flutter_test.dart';
import 'package:relay/core/ui/theme/relay_look.dart';
import 'package:relay/services/secure_storage/look_store.dart';
import 'package:relay/services/secure_storage/session_store.dart';

import 'session_store_test.dart' show FakeKeyValueStore;

void main() {
  test('missing, unknown and unreadable values use Fresh', () async {
    final storage = FakeKeyValueStore();
    final store = LookStore(storage);
    expect(await store.read(), RelayLook.fresh);
    storage.values[LookStore.key] = 'unknown';
    expect(await store.read(), RelayLook.fresh);
    storage.readError = StateError('unavailable');
    expect(await store.read(), RelayLook.fresh);
  });

  test('a late read uses Fresh', () async {
    final store = LookStore(_HangingStore());
    expect(await store.read(timeout: Duration.zero), RelayLook.fresh);
  });

  test('signing out preserves the look', () async {
    final storage = FakeKeyValueStore();
    final look = LookStore(storage);
    await look.write(RelayLook.pop);
    await SecureSessionStore(storage).clearSession();
    expect(await look.read(), RelayLook.pop);
  });
}

class _HangingStore extends FakeKeyValueStore {
  @override
  Future<String?> read(String key) => Completer<String?>().future;
}
