import 'package:relay/services/engine/account_engine.dart';

/// Hands every call straight on, as while an account is signed in.
class FakeAccountEngine implements AccountEngine {
  @override
  Future<T> runForAccount<T>(Future<T> Function() action) => action();

  @override
  Stream<T> watchForAccount<T>(Stream<T> Function() source) => source();
}
