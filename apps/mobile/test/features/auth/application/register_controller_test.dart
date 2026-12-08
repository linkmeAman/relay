import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:relay/core/errors/relay_failure.dart';
import 'package:relay/features/auth/application/register_controller.dart';
import 'package:relay/features/auth/data/auth_repository.dart';
import 'package:relay/services/secure_storage/session_store.dart';

import '../../../support/fakes.dart';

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
  });

  tearDown(() => container.dispose());

  test('register handle_taken surfaces the failure', () async {
    auth.failures['register'] = failure(RelayErrorCode.handleTaken);
    container.listen(registerControllerProvider, (previous, next) {});

    final ok = await container
        .read(registerControllerProvider.notifier)
        .register(handle: 'alice', email: 'a@b.co', password: 'password123');

    expect(ok, isFalse);
    expect(
      container.read(registerControllerProvider).failure?.code,
      RelayErrorCode.handleTaken,
    );
  });

  test('register success and uses the stored server url', () async {
    container.listen(registerControllerProvider, (previous, next) {});

    final ok = await container
        .read(registerControllerProvider.notifier)
        .register(handle: 'alice', email: 'a@b.co', password: 'password123');

    expect(ok, isTrue);
    expect(container.read(registerControllerProvider).success, isTrue);
    expect(auth.registerCalls, 1);
    expect(auth.lastServerUrl, 'http://10.0.2.2:8080');
  });
}
