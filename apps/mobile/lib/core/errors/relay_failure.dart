/// Stable error codes shared with the Rust engine and the server catalog
/// (CONTEXT §8/§13b). Unknown wire codes collapse to [RelayErrorCode.unknown].
enum RelayErrorCode {
  invalidRequest('invalid_request'),
  invalidToken('invalid_token'),
  invalidCode('invalid_code'),
  invalidCredentials('invalid_credentials'),
  unauthorized('unauthorized'),
  tokenReused('token_reused'),
  emailNotVerified('email_not_verified'),
  notFound('not_found'),
  handleTaken('handle_taken'),
  deviceLimit('device_limit'),
  internal('internal'),
  network('network'),
  notSignedIn('not_signed_in'),
  invalidInput('invalid_input'),
  unknown('unknown');

  const RelayErrorCode(this.wire);

  final String wire;

  static RelayErrorCode fromWire(String wire) {
    for (final code in values) {
      if (code.wire == wire) return code;
    }
    return unknown;
  }
}

/// Typed repository failure. [message] is diagnostic only and is never shown to
/// users; screens use the mapping in `relay_error_text.dart` (UID-041).
class RelayFailure implements Exception {
  const RelayFailure(this.code, [this.message = '']);

  final RelayErrorCode code;
  final String message;

  @override
  String toString() => 'RelayFailure(${code.wire})';
}
