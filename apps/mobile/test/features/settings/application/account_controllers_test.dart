import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:relay/core/errors/relay_failure.dart';
import 'package:relay/features/settings/application/home_controller.dart';
import 'package:relay/features/settings/application/lookup_controller.dart';
import 'package:relay/features/settings/data/account_models.dart';
import 'package:relay/features/settings/data/account_repository.dart';

import '../../../support/fakes.dart';

ProviderContainer _container(FakeAccountRepository account) {
  final container = ProviderContainer(
    overrides: [accountRepositoryProvider.overrideWithValue(account)],
  );
  addTearDown(container.dispose);
  return container;
}

void main() {
  test('home loads identity and devices', () async {
    final container = _container(FakeAccountRepository());

    final data = await container.read(homeControllerProvider.future);

    expect(data.identity.userId, 'user-1');
    expect(data.devices, hasLength(2));
    expect(data.devices.first.current, isTrue);
  });

  test('home surfaces a typed failure', () async {
    final account = FakeAccountRepository()
      ..failures['whoami'] = failure(RelayErrorCode.unauthorized);
    final container = _container(account);
    container.listen(homeControllerProvider, (previous, next) {});

    await expectLater(
      container.read(homeControllerProvider.future),
      throwsA(isA<RelayFailure>()),
    );
  });

  test('revoke removes another device and reloads', () async {
    final account = FakeAccountRepository();
    final container = _container(account);
    await container.read(homeControllerProvider.future);

    final error = await container
        .read(homeControllerProvider.notifier)
        .revoke('device-2');
    final data = container.read(homeControllerProvider).requireValue;

    expect(error, isNull);
    expect(account.revokedDeviceId, 'device-2');
    expect(
      data.devices.map((device) => device.id),
      isNot(contains('device-2')),
    );
  });

  test('revoke failure is returned without changing data', () async {
    final account = FakeAccountRepository()
      ..failures['revoke'] = failure(RelayErrorCode.deviceLimit);
    final container = _container(account);
    await container.read(homeControllerProvider.future);

    final error = await container
        .read(homeControllerProvider.notifier)
        .revoke('device-2');

    expect(error?.code, RelayErrorCode.deviceLimit);
    expect(
      container
          .read(homeControllerProvider)
          .requireValue
          .devices
          .map((device) => device.id),
      contains('device-2'),
    );
  });

  test('lookup finds a handle and handles not_found', () async {
    final account = FakeAccountRepository();
    final container = _container(account);
    container.listen(lookupControllerProvider, (previous, next) {});
    final controller = container.read(lookupControllerProvider.notifier);

    await controller.lookup('alice');
    expect(container.read(lookupControllerProvider).result?.handle, 'alice');

    account.failures['lookup'] = failure(RelayErrorCode.notFound);
    await controller.lookup('nobody');
    final state = container.read(lookupControllerProvider);
    expect(state.notFound, isTrue);
    expect(state.result, isNull);
  });

  test('lookup surfaces a non-not_found failure', () async {
    final account = FakeAccountRepository()
      ..failures['lookup'] = failure(RelayErrorCode.network);
    final container = _container(account);
    container.listen(lookupControllerProvider, (previous, next) {});

    await container.read(lookupControllerProvider.notifier).lookup('alice');

    expect(
      container.read(lookupControllerProvider).failure?.code,
      RelayErrorCode.network,
    );
  });

  test('account models expose a device label', () {
    expect(
      const RelayDevice(id: 'd', platform: 'ios', name: 'My Phone').label,
      'My Phone',
    );
    expect(const RelayDevice(id: 'd', platform: 'ios').label, 'ios');
    expect(const UserLookup(userId: 'u', handle: 'alice').handle, 'alice');
  });
}
