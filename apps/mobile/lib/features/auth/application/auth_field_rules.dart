import 'dart:convert';

import '../../../core/validation/relay_validators.dart';

/// How a password compares with the server's length rule (10 to 128
/// characters, counted in runes, never trimmed).
enum PasswordLength { tooShort, ok, tooLong }

/// The local field rules of the auth screens. They mirror the server so the
/// user is told locally what the server would reject (`design/13` §4).
abstract final class AuthFieldRules {
  /// The server's longest accepted email.
  static const int emailMaxLength = 254;

  /// The longest handle the username field accepts.
  static const int handleMaxLength = 32;

  static final RegExp _whitespace = RegExp(r'\s');

  /// The server's email rule: exactly one `@`, a non-empty local part, a
  /// domain with an inner `.`, at most 254 UTF-8 bytes and no spaces.
  static bool isEmail(String value) {
    if (value.isEmpty || utf8.encode(value).length > emailMaxLength) {
      return false;
    }
    if (_whitespace.hasMatch(value)) return false;
    final parts = value.split('@');
    if (parts.length != 2) return false;
    final local = parts[0];
    final domain = parts[1];
    if (local.isEmpty || domain.length < 3) return false;
    if (domain.startsWith('.') || domain.endsWith('.')) return false;
    final dot = domain.indexOf('.', 1);
    return dot > 0 && dot < domain.length - 1;
  }

  /// The server's handle rule: `^[a-z0-9_]{3,32}$`.
  static bool isHandle(String value) =>
      RelayValidators.handlePattern.hasMatch(value);

  static PasswordLength passwordLength(String value) {
    final length = value.runes.length;
    if (length < RelayValidators.passwordMinLength) {
      return PasswordLength.tooShort;
    }
    if (length > RelayValidators.passwordMaxLength) {
      return PasswordLength.tooLong;
    }
    return PasswordLength.ok;
  }

  /// Strips a pasted leading `@` and lower-cases, as the username fields do.
  static String normalizeHandle(String value) {
    final trimmed = value.trim();
    final bare = trimmed.startsWith('@') ? trimmed.substring(1) : trimmed;
    return bare.toLowerCase();
  }
}
