import 'package:flutter_test/flutter_test.dart';
import 'package:relay/features/auth/application/mask_email.dart';

void main() {
  test('keeps the first character and the domain', () {
    expect(maskEmail('alice@gmail.com'), 'a•••@gmail.com');
    expect(maskEmail('  bob@example.org '), 'b•••@example.org');
  });

  test('a one-character local part still hides the rest', () {
    expect(maskEmail('a@example.com'), 'a•••@example.com');
  });

  test('never shows a local part longer than one character', () {
    final masked = maskEmail('secret.person@example.com');
    expect(masked, isNot(contains('secret')));
    expect(masked, 's•••@example.com');
  });

  test('odd input never echoes the raw value', () {
    expect(maskEmail('not-an-email'), '•••');
    expect(maskEmail('@example.com'), '•••@example.com');
  });

  test('uses the first code point, not half a surrogate pair', () {
    expect(maskEmail('😀x@example.com'), '😀•••@example.com');
  });
}
