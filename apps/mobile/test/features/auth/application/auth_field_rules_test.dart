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
      'alice@example.',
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
