import 'package:flutter_test/flutter_test.dart';
import 'package:relay/core/validation/relay_validators.dart';

void main() {
  group('handle', () {
    test('accepts the server rule and lower-cases as typed', () {
      expect(RelayValidators.handle('alice'), isNull);
      expect(RelayValidators.handle('a1_b'), isNull);
      expect(RelayValidators.handle('abc'), isNull);
      expect(RelayValidators.handle('a' * 32), isNull);
      expect(RelayValidators.lowercasedHandle('ALICE'), 'alice');
      expect(
        RelayValidators.handle(RelayValidators.lowercasedHandle('ALICE')),
        isNull,
      );
    });

    test('rejects short, long, spaced and punctuated handles', () {
      expect(RelayValidators.handle(''), RelayFieldError.required);
      expect(RelayValidators.handle('ab'), RelayFieldError.handleFormat);
      expect(RelayValidators.handle('a' * 33), RelayFieldError.handleFormat);
      expect(RelayValidators.handle('Alice'), RelayFieldError.handleFormat);
      expect(RelayValidators.handle('al ice'), RelayFieldError.handleFormat);
      expect(RelayValidators.handle('al-ice'), RelayFieldError.handleFormat);
    });
  });

  group('email', () {
    test('accepts a normal address', () {
      expect(RelayValidators.email('alice@example.com'), isNull);
      expect(RelayValidators.email('a.b+c@mail.example.co'), isNull);
    });

    test('rejects empty and malformed addresses', () {
      expect(RelayValidators.email(''), RelayFieldError.required);
      expect(RelayValidators.email('alice'), RelayFieldError.emailFormat);
      expect(RelayValidators.email('alice@'), RelayFieldError.emailFormat);
      expect(
        RelayValidators.email('alice@example'),
        RelayFieldError.emailFormat,
      );
      expect(
        RelayValidators.email('a lice@example.com'),
        RelayFieldError.emailFormat,
      );
    });
  });

  group('password', () {
    test('counts Unicode characters and accepts 10 to 128', () {
      expect(RelayValidators.password('abcdefghij'), isNull);
      expect(RelayValidators.password('a' * 128), isNull);
      expect(RelayValidators.password('🔐' * 10), isNull);
      expect(RelayValidators.password(''), RelayFieldError.required);
    });

    test('rejects shorter and longer passwords', () {
      expect(
        RelayValidators.password('abcdefghi'),
        RelayFieldError.passwordLength,
      );
      expect(
        RelayValidators.password('a' * 129),
        RelayFieldError.passwordLength,
      );
    });

    test('never trims the password', () {
      expect(RelayValidators.password('   ten ten   '), isNull);
      expect(
        RelayValidators.password('  short  '),
        RelayFieldError.passwordLength,
      );
    });
  });

  test('confirmation must match', () {
    expect(RelayValidators.confirmation('secret12345', 'secret12345'), isNull);
    expect(
      RelayValidators.confirmation('secret12345', 'secret12346'),
      RelayFieldError.mismatch,
    );
    expect(
      RelayValidators.confirmation('', 'secret12345'),
      RelayFieldError.required,
    );
  });
}
