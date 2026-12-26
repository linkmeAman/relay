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
      'That username is taken. Try another.',
    );
    expect(
      relayFailureText(l10n, const RelayFailure(RelayErrorCode.notFound)),
      'No user matches that username.',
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
      "Your local data couldn't be opened. Try again.",
    );
    expect(
      relayFailureRetryable(const RelayFailure(RelayErrorCode.storage)),
      isTrue,
    );
  });

  test('stale has its own code and text, and reading again helps', () {
    const failure = RelayFailure(RelayErrorCode.stale);
    expect(RelayErrorCode.fromWire('stale'), RelayErrorCode.stale);
    expect(
      relayFailureText(l10n, failure),
      'This was changed in the meantime, maybe on another phone. '
      'Here is how it is now.',
    );
    expect(relayFailureRetryable(failure), isTrue);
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

  test('rate_limited has its own retryable text', () {
    expect(RelayErrorCode.fromWire('rate_limited'), RelayErrorCode.rateLimited);
    expect(
      relayFailureText(l10n, const RelayFailure(RelayErrorCode.rateLimited)),
      'Too many attempts. Wait a moment and try again.',
    );
    expect(
      relayFailureRetryable(const RelayFailure(RelayErrorCode.rateLimited)),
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

  group('auth screen contexts (design/13)', () {
    String text(
      RelayErrorCode code,
      RelayErrorContext context, {
      String? address,
      String? handle,
    }) => relayFailureText(
      l10n,
      RelayFailure(code),
      context: context,
      serverAddress: address,
      handle: handle,
    );

    const generic = 'Something went wrong on our side. Try again.';
    const unreachable =
        "Can't reach the server at http://192.168.1.46:8080. "
        "Check the address and that you're on the same Wi-Fi.";

    test('sign-up step 1: handle_taken names the username', () {
      expect(
        text(
          RelayErrorCode.handleTaken,
          RelayErrorContext.signUp,
          handle: 'al',
        ),
        '@al is taken. Try another.',
      );
    });

    test('sign-up step 3: invalid_request, network, internal, unknown', () {
      expect(
        text(RelayErrorCode.invalidRequest, RelayErrorContext.signUp),
        "Something in your details isn't right. Check them and try again.",
      );
      expect(
        text(
          RelayErrorCode.network,
          RelayErrorContext.signUp,
          address: 'http://192.168.1.46:8080',
        ),
        unreachable,
      );
      expect(text(RelayErrorCode.internal, RelayErrorContext.signUp), generic);
      expect(text(RelayErrorCode.unknown, RelayErrorContext.signUp), generic);
    });

    test('sign in: each listed code', () {
      expect(
        text(RelayErrorCode.invalidCredentials, RelayErrorContext.signIn),
        l10n.errorInvalidCredentials,
      );
      expect(
        // ADR-050: the server no longer sends it, so it has no own text.
        text(RelayErrorCode.emailNotVerified, RelayErrorContext.signIn),
        generic,
      );
      expect(
        text(RelayErrorCode.deviceLimit, RelayErrorContext.signIn),
        l10n.errorDeviceLimit,
      );
      expect(
        text(
          RelayErrorCode.network,
          RelayErrorContext.signIn,
          address: 'http://192.168.1.46:8080',
        ),
        unreachable,
      );
      expect(text(RelayErrorCode.internal, RelayErrorContext.signIn), generic);
    });

    test('code screens: handle_taken asks for another handle', () {
      expect(
        text(
          RelayErrorCode.handleTaken,
          RelayErrorContext.code,
          handle: 'alice',
        ),
        'That username is taken. Choose another; your password will be set '
        'when verification succeeds.',
      );
    });

    test('code screens: invalid_code, network, internal', () {
      expect(
        text(RelayErrorCode.invalidCode, RelayErrorContext.code),
        "That code didn't work. Check it, or send a new one.",
      );
      expect(
        text(
          RelayErrorCode.network,
          RelayErrorContext.code,
          address: 'http://192.168.1.46:8080',
        ),
        unreachable,
      );
      expect(text(RelayErrorCode.internal, RelayErrorContext.code), generic);
    });

    test('forgot password: invalid_request uses check-details instead of password length', () {
      expect(
        text(RelayErrorCode.invalidRequest, RelayErrorContext.forgotPassword),
        l10n.errorCheckDetails,
      );
      expect(
        text(RelayErrorCode.invalidInput, RelayErrorContext.forgotPassword),
        l10n.errorCheckDetails,
      );
      expect(
        text(RelayErrorCode.internal, RelayErrorContext.forgotPassword),
        generic,
      );
    });

    test(
      'reset password: invalid_code, invalid_request, network, internal',
      () {
        expect(
          text(RelayErrorCode.invalidCode, RelayErrorContext.resetPassword),
          "That code didn't work. Check it, or send a new one.",
        );
        expect(
          text(RelayErrorCode.invalidRequest, RelayErrorContext.resetPassword),
          l10n.validationPasswordLength,
        );
        expect(
          text(
            RelayErrorCode.network,
            RelayErrorContext.resetPassword,
            address: 'http://192.168.1.46:8080',
          ),
          unreachable,
        );
        expect(
          text(RelayErrorCode.internal, RelayErrorContext.resetPassword),
          generic,
        );
      },
    );

    test('every code has text in every context', () {
      for (final context in RelayErrorContext.values) {
        for (final code in RelayErrorCode.values) {
          expect(text(code, context), isNotEmpty, reason: '$context $code');
        }
      }
    });

    test('the general context keeps its own wording', () {
      expect(
        text(RelayErrorCode.internal, RelayErrorContext.general),
        'Something went wrong. Try again.',
      );
    });
  });
}
