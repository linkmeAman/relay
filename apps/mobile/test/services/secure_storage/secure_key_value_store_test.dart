import 'package:flutter_secure_storage/flutter_secure_storage.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:relay/services/secure_storage/secure_key_value_store.dart';

void main() {
  test('default Android options keep resetOnError off and other defaults', () {
    final store = FlutterSecureKeyValueStore();
    final options = store.storage.aOptions.toMap();

    expect(options, {
      ...AndroidOptions.defaultOptions.toMap(),
      'resetOnError': 'false',
    });
  });

  test('uses an injected storage instance unchanged', () {
    const storage = FlutterSecureStorage(
      aOptions: AndroidOptions(resetOnError: true),
    );

    expect(FlutterSecureKeyValueStore(storage).storage, same(storage));
  });
}
