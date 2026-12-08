import 'package:flutter_test/flutter_test.dart';
import 'package:relay/core/errors/relay_error_text.dart';
import 'package:relay/core/errors/relay_failure.dart';

void main() {
  test('every error code maps to user-facing text', () {
    for (final code in RelayErrorCode.values) {
      expect(relayFailureText(RelayFailure(code)), isNotEmpty);
    }
  });

  test('wire codes parse and unknown codes collapse', () {
    expect(
      RelayErrorCode.fromWire('invalid_credentials'),
      RelayErrorCode.invalidCredentials,
    );
    expect(RelayErrorCode.fromWire('nope'), RelayErrorCode.unknown);
  });

  test('retryable is limited to transient failures', () {
    expect(
      relayFailureRetryable(const RelayFailure(RelayErrorCode.network)),
      isTrue,
    );
    expect(
      relayFailureRetryable(
        const RelayFailure(RelayErrorCode.invalidCredentials),
      ),
      isFalse,
    );
    expect(relayFailureRetryable(StateError('unexpected')), isTrue);
  });
}
