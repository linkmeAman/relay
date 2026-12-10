import 'package:flutter_test/flutter_test.dart';
import 'package:relay/features/auth/application/auth_field_rules.dart';

void main() {
  test('email follows the server rule', () {
    for (final ok in ['a@b.co', 'alice@gmail.com', 'x.y+z@mail.example.org']) {
      expect(AuthFieldRules.isEmail(ok), isTrue, reason: ok);
    }
    for (final bad in [
      '',
      'alice',
      '@example.com',
      'alice@',
      'alice@example',
      'alice@.com',
      'alice@.foo.com',
      'alice@example.',
      'alice@example.com.',
      'a@b@example.com',
      'ali ce@example.com',
      'alice@example.com ',
      '${'a' * 250}@b.co',
    ]) {
      expect(AuthFieldRules.isEmail(bad), isFalse, reason: bad);
    }
  });

  test('email allows exactly 254 characters', () {
    final local = 'a' * (254 - '@b.co'.length);
    expect(AuthFieldRules.isEmail('$local@b.co'), isTrue);
    expect(AuthFieldRules.isEmail('a$local@b.co'), isFalse);
  });

  test('email length counts UTF-8 bytes, like the server', () {
    // Regression (cubic P2, auth_field_rules.dart:21): 125 two-byte "é"
    // characters plus "@b.co" are 130 characters but 255 UTF-8 bytes.
    expect(AuthFieldRules.isEmail('${'é' * 125}@b.co'), isFalse);
    // Exactly 254 UTF-8 bytes is still accepted.
    expect(AuthFieldRules.isEmail('${'é' * 124}a@b.co'), isTrue);
  });

  test('handle follows the server rule', () {
    expect(AuthFieldRules.isHandle('al'), isFalse);
    expect(AuthFieldRules.isHandle('alice_01'), isTrue);
    expect(AuthFieldRules.isHandle('Alice'), isFalse);
    expect(AuthFieldRules.isHandle('a' * 33), isFalse);
  });

  test('password length counts runes, 10 to 128', () {
    expect(AuthFieldRules.passwordLength('short'), PasswordLength.tooShort);
    expect(AuthFieldRules.passwordLength('a' * 10), PasswordLength.ok);
    expect(AuthFieldRules.passwordLength('😀' * 10), PasswordLength.ok);
    expect(AuthFieldRules.passwordLength('a' * 128), PasswordLength.ok);
    expect(AuthFieldRules.passwordLength('a' * 129), PasswordLength.tooLong);
  });

  test('a pasted handle loses its @ and capitals', () {
    expect(AuthFieldRules.normalizeHandle(' @Alice '), 'alice');
    expect(AuthFieldRules.normalizeHandle('bob'), 'bob');
  });
}
