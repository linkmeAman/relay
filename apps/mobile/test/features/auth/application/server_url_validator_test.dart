import 'package:flutter_test/flutter_test.dart';
import 'package:relay/features/auth/application/server_url_validator.dart';

void main() {
  group('format (any build)', () {
    for (final release in [false, true]) {
      test('rejects non-origins (release: $release)', () {
        for (final raw in [
          '',
          '   ',
          'relay.example.com',
          'ftp://relay.example.com',
          'https://',
          'https://relay.example.com/api',
          'https://relay.example.com?x=1',
          'https://relay.example.com#top',
          'https://user:pw@relay.example.com',
          'https://relay.example.com:99999',
        ]) {
          expect(
            validateServerUrl(raw, releaseMode: release).error,
            ServerUrlError.format,
            reason: raw,
          );
        }
      });
    }

    test('trims whitespace and trailing slashes', () {
      final check = validateServerUrl(
        '  https://relay.example.com///  ',
        releaseMode: true,
      );
      expect(check.error, isNull);
      expect(check.url, 'https://relay.example.com');
    });

    test('keeps an explicit port', () {
      expect(
        validateServerUrl('http://192.168.1.46:8080/', releaseMode: false).url,
        'http://192.168.1.46:8080',
      );
    });
  });

  group('release builds are https-only', () {
    test('release refuses http', () {
      final check = validateServerUrl(
        'http://192.168.1.46:8080',
        releaseMode: true,
      );
      expect(check.error, ServerUrlError.httpsRequired);
      expect(check.url, isNull);
    });

    test('release accepts https', () {
      expect(
        validateServerUrl('https://relay.example.com', releaseMode: true).url,
        'https://relay.example.com',
      );
    });

    test('debug and profile builds accept http', () {
      expect(
        validateServerUrl('http://127.0.0.1:8080', releaseMode: false).error,
        isNull,
      );
    });

    test('isUsableServerUrl follows the same mode', () {
      expect(isUsableServerUrl(null, releaseMode: false), isFalse);
      expect(isUsableServerUrl('', releaseMode: false), isFalse);
      expect(
        isUsableServerUrl('http://127.0.0.1:8080', releaseMode: false),
        isTrue,
      );
      expect(
        isUsableServerUrl('http://127.0.0.1:8080', releaseMode: true),
        isFalse,
      );
      expect(
        isUsableServerUrl('https://relay.example.com', releaseMode: true),
        isTrue,
      );
    });
  });

  test('the chip label is host and explicit port', () {
    expect(serverHostLabel('http://192.168.1.46:8080'), '192.168.1.46:8080');
    expect(serverHostLabel('https://relay.example.com'), 'relay.example.com');
    expect(serverHostLabel('http://[::1]:8080'), '[::1]:8080');
  });
}
