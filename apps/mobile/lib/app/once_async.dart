/// Shares an asynchronous initialization, retrying if it fails.
class OnceAsync {
  Future<void>? _future;

  Future<void> run(Future<void> Function() init) =>
      _future ??= Future<void>.sync(init)
          .catchError((Object error, StackTrace stack) {
            _future = null;
            Error.throwWithStackTrace(error, stack);
          });
}
