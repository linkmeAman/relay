import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:relay/core/errors/relay_failure.dart';
import 'package:relay/features/auth/application/verify_email_controller.dart';
import 'package:relay/features/auth/data/auth_repository.dart';
import 'package:relay/services/secure_storage/session_store.dart';

import '../../../support/fakes.dart';

void main() {
  test('verify invalid_code surfaces the failure', () async {
    final auth = FakeAuthRepository()
      ..failures['verify'] = failure(RelayErrorCode.invalidCode);
    final container = ProviderContainer(
      overrides: [
        authRepositoryProvider.overrideWithValue(auth),
        sessionStoreProvider.overrideWithValue(FakeSessionStore()),
      ],
    );
    addTearDown(container.dispose);
    container.listen(verifyEmailControllerProvider, (previous, next) {});

    final ok = await container
        .read(verifyEmailControllerProvider.notifier)
        .verify('a@example.test', '000000');

    expect(ok, isFalse);
    expect(
      container.read(verifyEmailControllerProvider).failure?.code,
      RelayErrorCode.invalidCode,
    );
  });

  test('verify success sets success state', () async {
    final container = ProviderContainer(
      overrides: [
        authRepositoryProvider.overrideWithValue(FakeAuthRepository()),
        sessionStoreProvider.overrideWithValue(FakeSessionStore()),
      ],
    );
    addTearDown(container.dispose);
    container.listen(verifyEmailControllerProvider, (previous, next) {});

    await container
        .read(verifyEmailControllerProvider.notifier)
        .verify('a@example.test', '483920');

    expect(container.read(verifyEmailControllerProvider).success, isTrue);
  });
}
