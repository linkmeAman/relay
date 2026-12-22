import 'dart:async';

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:relay/core/errors/relay_failure.dart';
import 'package:relay/features/auth/application/session_controller.dart';
import 'package:relay/features/auth/application/session_state.dart';
import 'package:relay/features/auth/application/sign_up_controller.dart';
import 'package:relay/features/auth/data/auth_repository.dart';
import 'package:relay/services/secure_storage/session_store.dart';

import '../../../support/fakes.dart';

const String _password = 'correct horse battery';

/// A store whose read fails, as a secure-store read can (cubic P2,
/// sign_up_controller.dart:158).
class _ThrowingStore extends FakeSessionStore {
  @override
  Future<String?> readServerUrl() async =>
      throw StateError('store unavailable');
}

class _GatedServerStore extends FakeSessionStore {
  final Completer<String?> serverUrlGate = Completer<String?>();

  @override
  Future<String?> readServerUrl() => serverUrlGate.future;
}

void main() {
  late FakeAuthRepository auth;
  late FakeSessionStore store;
  late ProviderContainer container;

  setUp(() {
    auth = FakeAuthRepository();
    store = FakeSessionStore()..serverUrl = 'http://10.0.2.2:8080';
    container = ProviderContainer(
      overrides: [
        authRepositoryProvider.overrideWithValue(auth),
        sessionStoreProvider.overrideWithValue(store),
      ],
    );
    container.listen(signUpControllerProvider, (previous, next) {});
  });

  tearDown(() => container.dispose());

  SignUpController controller() =>
      container.read(signUpControllerProvider.notifier);
  SignUpState state() => container.read(signUpControllerProvider);

  void fillForm() {
    controller()
      ..submitHandle('alice')
      ..submitEmail('alice@example.com');
  }

  test('steps move forward and back', () {
    expect(state().step, 1);
    controller().submitHandle('alice');
    expect(state().step, 2);
    expect(state().forward, isTrue);
    controller().submitEmail('alice@example.com');
    expect(state().step, 3);
    controller().back();
    expect(state().step, 2);
    expect(state().forward, isFalse);
    controller()
      ..back()
      ..back();
    expect(state().step, 1);
    expect(state().handle, 'alice');
  });

  // Ported from register_controller_test: "register handle_taken surfaces
  // the failure"; it now also returns to step 1 (design/13 §4.3).
  test('register handle_taken surfaces the failure on step 1', () async {
    auth.failures['register'] = failure(RelayErrorCode.handleTaken);
    fillForm();

    final ok = await controller().register(_password);

    expect(ok, isFalse);
    expect(state().failure?.code, RelayErrorCode.handleTaken);
    expect(state().step, 1);
    expect(state().phase, SignUpPhase.form);
    expect(state().busy, isFalse);
  });

  // Ported from register_controller_test: "register success and uses the
  // stored server url"; success is now the code phase.
  test('register success uses the stored server url', () async {
    fillForm();

    final ok = await controller().register(_password);

    expect(ok, isTrue);
    expect(state().phase, SignUpPhase.code);
    expect(auth.registerCalls, 1);
    expect(auth.lastServerUrl, 'http://10.0.2.2:8080');
  });

  test('other failures stay on step 3', () async {
    auth.failures['register'] = failure(RelayErrorCode.network);
    fillForm();

    expect(await controller().register(_password), isFalse);
    expect(state().step, 3);
    expect(state().failure?.code, RelayErrorCode.network);
  });

  test('the password never appears in provider state', () async {
    fillForm();
    await controller().register(_password);
    controller().markVerified();

    final current = state();
    expect(current.toString(), isNot(contains(_password)));
    expect(current.toString(), isNot(contains('alice@example.com')));
    for (final field in [current.handle, current.email]) {
      expect(field, isNot(contains(_password)));
    }
  });

  // ADR-051: the handle the verification sent can differ from the one picked
  // in step 1, and the registration password is never used again.
  test('signIn uses exactly the handle and password it is given', () async {
    fillForm();
    await controller().register(_password);
    controller().markVerified();
    expect(state().phase, SignUpPhase.verified);

    expect(
      await controller().signIn(handle: 'alice2', password: 'chosen password'),
      isTrue,
    );
    expect(auth.loginCalls, 1);
    expect(auth.lastLoginHandle, 'alice2');
    expect(auth.lastLoginPassword, 'chosen password');
    expect(state().toString(), isNot(contains('chosen password')));
    expect(
      container.read(sessionControllerProvider).status,
      SessionStatus.signedIn,
    );
  });

  test(
    'signIn returns false instead of throwing when the store read fails',
    () async {
      // Regression (cubic P2, sign_up_controller.dart:158): the read error
      // used to escape signIn, skipping password clearing and the sign-in
      // fallback in the screen's _onVerified.
      final throwingContainer = ProviderContainer(
        overrides: [
          authRepositoryProvider.overrideWithValue(auth),
          sessionStoreProvider.overrideWithValue(_ThrowingStore()),
        ],
      );
      addTearDown(throwingContainer.dispose);
      throwingContainer.listen(signUpControllerProvider, (previous, next) {});
      final throwingController = throwingContainer.read(
        signUpControllerProvider.notifier,
      );
      throwingController
        ..submitHandle('alice')
        ..submitEmail('alice@example.com');

      expect(
        await throwingController.signIn(handle: 'alice', password: _password),
        isFalse,
      );
      expect(auth.loginCalls, 0);
    },
  );

  test('start over resets every field', () async {
    fillForm();
    await controller().register(_password);
    controller().startOver();

    expect(state().step, 1);
    expect(state().phase, SignUpPhase.form);
    expect(state().handle, isEmpty);
    expect(state().email, isEmpty);
  });

  test('disposing mid-register completes without touching state', () async {
    auth.registerGate = Completer<void>();
    fillForm();

    final pending = controller().register(_password);
    await Future<void>.delayed(Duration.zero);
    expect(auth.registerCalls, 1);

    container.dispose();
    auth.registerGate!.complete();
    expect(await pending, isTrue);
  });

  test(
    'disposing mid-register failure reports false without touching state',
    () async {
      auth
        ..registerGate = Completer<void>()
        ..failures['register'] = failure(RelayErrorCode.handleTaken);
      fillForm();

      final pending = controller().register(_password);
      await Future<void>.delayed(Duration.zero);
      expect(auth.registerCalls, 1);

      container.dispose();
      auth.registerGate!.complete();
      expect(await pending, isFalse);
    },
  );

  test(
    'signIn uses handle captured before await if autoDisposed mid-read',
    () async {
      final gatedStore = _GatedServerStore()
        ..serverUrl = 'http://10.0.2.2:8080';
      final gatedContainer = ProviderContainer(
        overrides: [
          authRepositoryProvider.overrideWithValue(auth),
          sessionStoreProvider.overrideWithValue(gatedStore),
        ],
      );
      addTearDown(gatedContainer.dispose);
      final sub = gatedContainer.listen(signUpControllerProvider, (_, _) {});
      final ctrl = gatedContainer.read(signUpControllerProvider.notifier)
        ..submitHandle('alice')
        ..submitEmail('alice@example.com');

      final pending = ctrl.signIn(handle: 'alice', password: _password);
      sub.close();
      await gatedContainer.pump();
      gatedStore.serverUrlGate.complete('http://10.0.2.2:8080');

      expect(await pending, isTrue);
      expect(auth.loginCalls, 1);
      expect(auth.lastLoginHandle, 'alice');
    },
  );
}
