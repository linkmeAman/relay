/// Stable error codes shared with the Rust engine and the server catalog
/// (CONTEXT §8/§13b). Unknown wire codes collapse to [RelayErrorCode.unknown].
enum RelayErrorCode {
  invalidRequest('invalid_request'),
  invalidToken('invalid_token'),
  invalidCode('invalid_code'),
  invalidCredentials('invalid_credentials'),
  deletionUnavailable('deletion_unavailable'),
  unauthorized('unauthorized'),
  tokenReused('token_reused'),
  emailNotVerified('email_not_verified'),
  notFound('not_found'),
  handleTaken('handle_taken'),
  deviceLimit('device_limit'),
  rateLimited('rate_limited'),
  internal('internal'),
  network('network'),
  notSignedIn('not_signed_in'),
  invalidInput('invalid_input'),

  /// The change was made for a state that is no longer the newest one, for
  /// example because another device changed it (ADR-064). Read it again.
  stale('stale'),

  /// The engine holds no chat configuration, which an engine restart leaves
  /// behind; repositories configure again and retry once (CE-020, ADR-032 §5).
  chatNotConfigured('chat_not_configured'),

  /// The local database can't be opened or migrated; every `storage_*` wire
  /// code maps here (ADR-032 §5).
  storage('storage'),
  unknown('unknown');

  const RelayErrorCode(this.wire);

  final String wire;

  /// Prefix shared by the engine's local-storage codes, such as
  /// `storage_unreadable` and `storage_corrupt` (ADR-032 §5).
  static const String _storagePrefix = 'storage_';

  static RelayErrorCode fromWire(String wire) {
    if (wire.startsWith(_storagePrefix)) return storage;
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
