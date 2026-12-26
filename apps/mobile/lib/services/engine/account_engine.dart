/// The engine of one signed-in account, for the features that sit on its
/// encrypted store without knowing the chats (UIA-015, ADR-066).
abstract interface class AccountEngine {
  /// Runs [action], a call to the engine. An answer or error that comes after
  /// the account has ended is replaced by `not_signed_in`.
  Future<T> runForAccount<T>(Future<T> Function() action);

  /// Follows [source], a stream of the engine. It ends with the account; a
  /// stream that ends is followed again. Its failures never touch the chats'
  /// own configuration (CE-020).
  Stream<T> watchForAccount<T>(Stream<T> Function() source);
}
