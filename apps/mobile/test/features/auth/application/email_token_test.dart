import 'package:flutter_test/flutter_test.dart';
import 'package:relay/features/auth/application/email_token.dart';

void main() {
  test('a bare code is returned unchanged', () {
    expect(extractEmailToken('abc123'), 'abc123');
  });

  test('a whole verification link yields its token', () {
    expect(
      extractEmailToken('http://10.0.2.2:8080/verify-email?token=abc123'),
      'abc123',
    );
  });

  test('a link with extra parameters yields only the token', () {
    expect(
      extractEmailToken(
        'https://relay.example/reset-password'
        '?token=abc123&email=alice%40example.com',
      ),
      'abc123',
    );
  });

  test('surrounding whitespace is ignored', () {
    expect(
      extractEmailToken('  http://10.0.2.2:8080/verify-email?token=abc123 \n'),
      'abc123',
    );
    expect(extractEmailToken('  abc123  '), 'abc123');
  });

  test('text that is not a link is returned trimmed', () {
    expect(extractEmailToken('paste the code abc123'), 'paste the code abc123');
    expect(extractEmailToken('   '), '');
  });
}
