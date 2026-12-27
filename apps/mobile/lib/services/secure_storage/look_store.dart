import '../../core/ui/theme/relay_look.dart';
import 'secure_key_value_store.dart';

class LookStore {
  LookStore(this._storage);
  static const key = 'relay.look';
  final SecureKeyValueStore _storage;

  Future<RelayLook> read({
    Duration timeout = const Duration(milliseconds: 500),
  }) async {
    try {
      return RelayLook.parse(await _storage.read(key).timeout(timeout));
    } on Object {
      return RelayLook.fresh;
    }
  }

  Future<void> write(RelayLook look) => _storage.write(key, look.storedName);
}
