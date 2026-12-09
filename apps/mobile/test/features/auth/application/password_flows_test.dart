import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:relay/core/errors/relay_failure.dart';
import 'package:relay/features/auth/application/forgot_password_controller.dart';
import 'package:relay/features/auth/data/auth_repository.dart';
import 'package:relay/services/secure_storage/session_store.dart';

import '../../../support/fakes.dart';

ProviderContainer _container(FakeAuthRepository auth) {
  final container = ProviderContainer(
    overrides: [
      authRepositoryProvider.overrideWithValue(auth),
      sessionStoreProvider.overrideWithValue(FakeSessionStore()),
    ],
  );
  addTearDown(container.dispose);
  return container;
}

void main() {
  test('forgot password reports success for a known email', () async {
    final container = _container(FakeAuthRepository());
    container.listen(forgotPasswordControllerProvider, (previous, next) {});

    final ok = await container
        .read(forgotPasswordControllerProvider.notifier)
        .request('alice@example.com');

    expect(ok, isTrue);
    expect(container.read(forgotPasswordControllerProvider).success, isTrue);
  });

  test('forgot password network failure is surfaced', () async {
    final auth = FakeAuthRepository()
      ..failures['forgot'] = failure(RelayErrorCode.network);
    final container = _container(auth);
    container.listen(forgotPasswordControllerProvider, (previous, next) {});

    final ok = await container
        .read(forgotPasswordControllerProvider.notifier)
        .request('alice@example.com');

    expect(ok, isFalse);
    expect(
      container.read(forgotPasswordControllerProvider).failure?.code,
      RelayErrorCode.network,
    );
  });
}
