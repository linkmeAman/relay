import 'package:flutter_test/flutter_test.dart';
import 'package:relay/core/errors/bridge_error_mapper.dart';
import 'package:relay/core/errors/relay_failure.dart';

class _TestBridgeException implements Exception {
  const _TestBridgeException(this.code, this.message);

  final String code;
  final String message;
}

BridgeErrorFields? _unwrap(Object error) {
  if (error is _TestBridgeException) {
    return (code: error.code, message: error.message);
  }
  return null;
}

void main() {
  test('mapBridgeError maps every known wire code and collapses unknown', () {
    const cases = <(String, RelayErrorCode)>[
      ('invalid_request', RelayErrorCode.invalidRequest),
      ('invalid_token', RelayErrorCode.invalidToken),
      ('invalid_code', RelayErrorCode.invalidCode),
      ('invalid_credentials', RelayErrorCode.invalidCredentials),
      ('unauthorized', RelayErrorCode.unauthorized),
      ('token_reused', RelayErrorCode.tokenReused),
      ('email_not_verified', RelayErrorCode.emailNotVerified),
      ('not_found', RelayErrorCode.notFound),
      ('handle_taken', RelayErrorCode.handleTaken),
      ('device_limit', RelayErrorCode.deviceLimit),
      ('internal', RelayErrorCode.internal),
      ('network', RelayErrorCode.network),
      ('not_signed_in', RelayErrorCode.notSignedIn),
      ('invalid_input', RelayErrorCode.invalidInput),
      ('unexpected_code', RelayErrorCode.unknown),
    ];

    for (final (wire, expected) in cases) {
      final failure = mapBridgeError(code: wire, message: 'diagnostic text');
      expect(failure.code, expected);
      expect(failure.message, 'diagnostic text');
      expect(failure.toString(), isNot(contains('diagnostic text')));
    }
  });

  test('rate_limited maps to its own code', () {
    final failure = mapBridgeError(code: 'rate_limited');
    expect(failure.code, RelayErrorCode.rateLimited);
    expect(RelayErrorCode.fromWire('rate_limited'), RelayErrorCode.rateLimited);
  });

  test(
    'guardBridgeCall maps extracted bridge errors and unknown objects',
    () async {
      await expectLater(
        guardBridgeCall<void>(
          () async =>
              throw const _TestBridgeException('invalid_credentials', 'bad'),
          unwrapBridgeError: _unwrap,
        ),
        throwsA(
          isA<RelayFailure>()
              .having((f) => f.code, 'code', RelayErrorCode.invalidCredentials)
              .having((f) => f.message, 'message', 'bad'),
        ),
      );

      await expectLater(
        guardBridgeCall<void>(
          () async => throw StateError('boom'),
          unwrapBridgeError: _unwrap,
        ),
        throwsA(
          isA<RelayFailure>().having(
            (f) => f.code,
            'code',
            RelayErrorCode.internal,
          ),
        ),
      );

      await expectLater(
        guardBridgeCall<void>(
          () async =>
              throw const RelayFailure(RelayErrorCode.network, 'offline'),
          unwrapBridgeError: _unwrap,
        ),
        throwsA(
          isA<RelayFailure>().having(
            (f) => f.code,
            'code',
            RelayErrorCode.network,
          ),
        ),
      );
    },
  );

  test('guardBridgeSync maps extracted bridge errors synchronously', () {
    expect(
      () => guardBridgeSync<void>(
        () => throw const _TestBridgeException('invalid_input', 'bad url'),
        unwrapBridgeError: _unwrap,
      ),
      throwsA(
        isA<RelayFailure>().having(
          (f) => f.code,
          'code',
          RelayErrorCode.invalidInput,
        ),
      ),
    );
  });
}
