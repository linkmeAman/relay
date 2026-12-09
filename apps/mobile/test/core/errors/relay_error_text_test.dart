import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:relay/core/errors/relay_error_text.dart';
import 'package:relay/core/errors/relay_failure.dart';
import 'package:relay/core/l10n/app_localizations.dart';

void main() {
  final l10n = lookupAppLocalizations(const Locale('en'));

  test('every error code maps to user-facing text', () {
    for (final code in RelayErrorCode.values) {
      expect(relayFailureText(l10n, RelayFailure(code)), isNotEmpty);
    }
  });

  test('distinct error codes do not share copy', () {
    expect(
      relayFailureText(l10n, const RelayFailure(RelayErrorCode.network)),
      'Cannot reach the server. Check the address and your connection.',
    );
    expect(
      relayFailureText(l10n, const RelayFailure(RelayErrorCode.handleTaken)),
      'That handle is already taken.',
    );
  });

  test('wire codes parse and unknown codes collapse', () {
    expect(
      RelayErrorCode.fromWire('invalid_credentials'),
      RelayErrorCode.invalidCredentials,
    );
    expect(RelayErrorCode.fromWire('nope'), RelayErrorCode.unknown);
  });

  test('every storage_* code maps to storage with its own text', () {
    for (final wire in [
      'storage_unreadable',
      'storage_newer_schema',
      'storage_corrupt',
      'storage_migration',
    ]) {
      expect(RelayErrorCode.fromWire(wire), RelayErrorCode.storage);
    }
    expect(
      relayFailureText(l10n, const RelayFailure(RelayErrorCode.storage)),
      "Your local data couldn't be opened. Try again, or sign out and back in.",
    );
    expect(
      relayFailureRetryable(const RelayFailure(RelayErrorCode.storage)),
      isTrue,
    );
  });

  test('chat_not_configured parses to its own transient code', () {
    expect(
      RelayErrorCode.fromWire('chat_not_configured'),
      RelayErrorCode.chatNotConfigured,
    );
    expect(
      relayFailureText(
        l10n,
        const RelayFailure(RelayErrorCode.chatNotConfigured),
      ),
      'Something went wrong. Try again.',
    );
    expect(
      relayFailureRetryable(
        const RelayFailure(RelayErrorCode.chatNotConfigured),
      ),
      isTrue,
    );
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
