import 'dart:async';

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:relay/core/errors/relay_failure.dart';
import 'package:relay/features/auth/application/code_entry_controller.dart';
import 'package:relay/features/auth/data/auth_repository.dart';
import 'package:relay/services/secure_storage/session_store.dart';

import '../../../support/fakes.dart';

const String _password = 'chosen password';

ProviderContainer _container(FakeAuthRepository auth, CodePurpose purpose) {
  final container = ProviderContainer(
    overrides: [
      authRepositoryProvider.overrideWithValue(auth),
      sessionStoreProvider.overrideWithValue(FakeSessionStore()),
    ],
  );
  addTearDown(container.dispose);
  container.listen(codeEntryControllerProvider(purpose), (previous, next) {});
  return container;
}

void main() {
  group('verify email', () {
    const purpose = CodePurpose.verifyEmail;

    // Ported from verify_email_controller_test.
    test('verify invalid_code surfaces the failure', () async {
      final auth = FakeAuthRepository()
        ..failures['verify'] = failure(RelayErrorCode.invalidCode);
      final container = _container(auth, purpose);

      final ok = await container
          .read(codeEntryControllerProvider(purpose).notifier)
          .verify('a@example.test', '000000', newPassword: _password);

      expect(ok, isFalse);
      expect(
        container.read(codeEntryControllerProvider(purpose)).failure?.code,
        RelayErrorCode.invalidCode,
      );
    });

    // Ported from verify_email_controller_test.
    test('verify success sets success state', () async {
      final auth = FakeAuthRepository();
      final container = _container(auth, purpose);

      await container
          .read(codeEntryControllerProvider(purpose).notifier)
          .verify('a@example.test', '483920', newPassword: _password);

      expect(container.read(codeEntryControllerProvider(purpose)).done, isTrue);
      expect(auth.lastVerifyEmail, 'a@example.test');
      expect(auth.lastVerifyCode, '483920');
      expect(auth.lastVerifyPassword, _password);
      expect(auth.lastVerifyHandle, isNull);
    });

    test('verify sends the handle it is given', () async {
      final auth = FakeAuthRepository();
      final container = _container(auth, purpose);

      await container
          .read(codeEntryControllerProvider(purpose).notifier)
          .verify(
            'a@example.test',
            '483920',
            newPassword: _password,
            handle: 'alice',
          );

      expect(auth.lastVerifyHandle, 'alice');
      expect(auth.lastVerifyPassword, _password);
    });

    // ADR-051: the retry sends everything again, so state keeps nothing.
    test('handle_taken surfaces and a retry sends all four values', () async {
      final auth = FakeAuthRepository()
        ..failures['verify'] = failure(RelayErrorCode.handleTaken);
      final container = _container(auth, purpose);
      final controller = container.read(
        codeEntryControllerProvider(purpose).notifier,
      );

      expect(
        await controller.verify(
          'a@example.test',
          '483920',
          newPassword: _password,
          handle: 'alice',
        ),
        isFalse,
      );
      final state = container.read(codeEntryControllerProvider(purpose));
      expect(state.failure?.code, RelayErrorCode.handleTaken);
      expect(state.done, isFalse);
      expect('$state ${state.failure}', isNot(contains(_password)));
      expect('$state ${state.failure}', isNot(contains('483920')));

      auth.failures.clear();
      expect(
        await controller.verify(
          'a@example.test',
          '483920',
          newPassword: _password,
          handle: 'alice2',
        ),
        isTrue,
      );
      expect(auth.verifyCalls, 2);
      expect(auth.lastVerifyEmail, 'a@example.test');
      expect(auth.lastVerifyCode, '483920');
      expect(auth.lastVerifyPassword, _password);
      expect(auth.lastVerifyHandle, 'alice2');
    });

    test('a new try clears the last failure while busy', () async {
      final auth = FakeAuthRepository()
        ..failures['verify'] = failure(RelayErrorCode.invalidCode);
      final container = _container(auth, purpose);
      final controller = container.read(
        codeEntryControllerProvider(purpose).notifier,
      );
      await controller.verify(
        'a@example.test',
        '000000',
        newPassword: _password,
      );

      final pending = controller.verify(
        'a@example.test',
        '111111',
        newPassword: _password,
      );
      final busy = container.read(codeEntryControllerProvider(purpose));
      expect(busy.busy, isTrue);
      expect(busy.failure, isNull);
      await pending;
      expect(auth.verifyCalls, 2);
    });

    test(
      'resend and clearing errors cannot release an in-flight verify',
      () async {
        final auth = FakeAuthRepository()..verifyGate = Completer<void>();
        final container = _container(auth, purpose);
        final controller = container.read(
          codeEntryControllerProvider(purpose).notifier,
        );
        final first = controller.verify(
          'a@example.test',
          '123456',
          newPassword: _password,
        );
        await Future<void>.delayed(Duration.zero);
        expect(auth.verifyCalls, 1);
        expect(await controller.resend('a@example.test'), isFalse);
        controller.clearFailure();
        expect(
          container.read(codeEntryControllerProvider(purpose)).busy,
          isTrue,
        );
        expect(
          await controller.verify(
            'a@example.test',
            '123456',
            newPassword: _password,
          ),
          isFalse,
        );
        expect(auth.verifyCalls, 1);
        expect(auth.resendCalls, 0);
        auth.verifyGate!.complete();
        expect(await first, isTrue);
      },
    );

    test('resend asks for a verification code', () async {
      final auth = FakeAuthRepository();
      final container = _container(auth, purpose);

      expect(
        await container
            .read(codeEntryControllerProvider(purpose).notifier)
            .resend('a@example.test'),
        isTrue,
      );
      expect(auth.resendCalls, 1);
      expect(auth.lastResendEmail, 'a@example.test');
      expect(
        container.read(codeEntryControllerProvider(purpose)).done,
        isFalse,
      );
    });

    // Regression (cubic P2, code_entry_controller.dart:108): navigating
    // away disposes this auto-disposed controller mid-request; completing
    // the request afterwards must not touch state or throw.
    test('disposing mid-verify completes without touching state', () async {
      final auth = FakeAuthRepository()..verifyGate = Completer<void>();
      final container = ProviderContainer(
        overrides: [
          authRepositoryProvider.overrideWithValue(auth),
          sessionStoreProvider.overrideWithValue(FakeSessionStore()),
        ],
      );
      addTearDown(container.dispose);
      container.listen(codeEntryControllerProvider(purpose), (_, _) {});
      final pending = container
          .read(codeEntryControllerProvider(purpose).notifier)
          .verify('a@example.test', '123456', newPassword: _password);
      await Future<void>.delayed(Duration.zero);
      expect(auth.verifyCalls, 1);

      container.dispose();
      auth.verifyGate!.complete();
      expect(await pending, isTrue);
    });

    test(
      'disposing mid-verify reports failure without touching state',
      () async {
        final auth = FakeAuthRepository()
          ..verifyGate = Completer<void>()
          ..failures['verify'] = failure(RelayErrorCode.invalidCode);
        final container = ProviderContainer(
          overrides: [
            authRepositoryProvider.overrideWithValue(auth),
            sessionStoreProvider.overrideWithValue(FakeSessionStore()),
          ],
        );
        addTearDown(container.dispose);
        container.listen(codeEntryControllerProvider(purpose), (_, _) {});
        final pending = container
            .read(codeEntryControllerProvider(purpose).notifier)
            .verify('a@example.test', '000000', newPassword: _password);
        await Future<void>.delayed(Duration.zero);
        expect(auth.verifyCalls, 1);

        container.dispose();
        auth.verifyGate!.complete();
        expect(await pending, isFalse);
      },
    );
  });

  group('reset password', () {
    const purpose = CodePurpose.resetPassword;

    // Ported from password_flows_test.
    test('reset password invalid_code surfaces the failure', () async {
      final auth = FakeAuthRepository()
        ..failures['reset'] = failure(RelayErrorCode.invalidCode);
      final container = _container(auth, purpose);

      final ok = await container
          .read(codeEntryControllerProvider(purpose).notifier)
          .verify('a@example.test', '000000', newPassword: 'password123');

      expect(ok, isFalse);
      expect(
        container.read(codeEntryControllerProvider(purpose)).failure?.code,
        RelayErrorCode.invalidCode,
      );
    });

    // Ported from password_flows_test.
    test('reset password success sets success state', () async {
      final auth = FakeAuthRepository();
      final container = _container(auth, purpose);

      await container
          .read(codeEntryControllerProvider(purpose).notifier)
          .verify('a@example.test', '483920', newPassword: 'password123');

      expect(container.read(codeEntryControllerProvider(purpose)).done, isTrue);
      expect(auth.lastResetEmail, 'a@example.test');
      expect(auth.lastResetCode, '483920');
    });

    test('resend sends a new reset code', () async {
      final auth = FakeAuthRepository()
        ..failures['forgot'] = failure(RelayErrorCode.network);
      final container = _container(auth, purpose);

      final ok = await container
          .read(codeEntryControllerProvider(purpose).notifier)
          .resend('a@example.test');

      expect(ok, isFalse);
      expect(
        container.read(codeEntryControllerProvider(purpose)).failure?.code,
        RelayErrorCode.network,
      );
    });
  });
}
