import 'relay_failure.dart';

/// Diagnostic fields extracted from a generated bridge error without coupling
/// `core/errors/` to `bridge/` (UIA-015, UID-041).
typedef BridgeErrorFields = ({String code, String message});

/// Extracts `(code, message)` from a generated bridge exception when present.
typedef BridgeErrorExtractor = BridgeErrorFields? Function(Object error);

/// Maps a flat bridge `(code, message)` pair to a typed [RelayFailure] (UID-041).
RelayFailure mapBridgeError({required String code, String message = ''}) {
  return RelayFailure(RelayErrorCode.fromWire(code), message);
}

/// Runs an asynchronous bridge call, mapping bridge errors via [mapBridgeError]
/// and collapsing unexpected exceptions to [RelayErrorCode.internal].
Future<T> guardBridgeCall<T>(
  Future<T> Function() action, {
  required BridgeErrorExtractor unwrapBridgeError,
}) async {
  try {
    return await action();
  } on RelayFailure {
    rethrow;
  } on Object catch (error) {
    final fields = unwrapBridgeError(error);
    if (fields != null) {
      throw mapBridgeError(code: fields.code, message: fields.message);
    }
    throw const RelayFailure(RelayErrorCode.internal);
  }
}

/// Runs a synchronous bridge call, mapping bridge errors via [mapBridgeError]
/// and collapsing unexpected exceptions to [RelayErrorCode.internal].
T guardBridgeSync<T>(
  T Function() action, {
  required BridgeErrorExtractor unwrapBridgeError,
}) {
  try {
    return action();
  } on RelayFailure {
    rethrow;
  } on Object catch (error) {
    final fields = unwrapBridgeError(error);
    if (fields != null) {
      throw mapBridgeError(code: fields.code, message: fields.message);
    }
    throw const RelayFailure(RelayErrorCode.internal);
  }
}
