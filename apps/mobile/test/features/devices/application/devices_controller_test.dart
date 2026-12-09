import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:relay/core/errors/relay_failure.dart';
import 'package:relay/features/devices/application/devices_controller.dart';
import 'package:relay/features/devices/data/device_models.dart';
import 'package:relay/features/devices/data/devices_repository.dart';

import '../../../support/fakes.dart';

ProviderContainer _container(FakeDevicesRepository devices) {
  final container = ProviderContainer(
    overrides: [devicesRepositoryProvider.overrideWithValue(devices)],
  );
  addTearDown(container.dispose);
  return container;
}

void main() {
  test('devices load with this device first', () async {
    final container = _container(FakeDevicesRepository());

    final devices = await container.read(devicesControllerProvider.future);

    expect(devices, hasLength(2));
    expect(devices.first.current, isTrue);
  });

  test('devices surface a typed failure', () async {
    final devices = FakeDevicesRepository()
      ..failures['list'] = failure(RelayErrorCode.unauthorized);
    final container = _container(devices);
    container.listen(devicesControllerProvider, (previous, next) {});

    await expectLater(
      container.read(devicesControllerProvider.future),
      throwsA(isA<RelayFailure>()),
    );
  });

  test('revoke removes another device and reloads', () async {
    final devices = FakeDevicesRepository();
    final container = _container(devices);
    await container.read(devicesControllerProvider.future);

    final error = await container
        .read(devicesControllerProvider.notifier)
        .revoke('device-2');
    final data = container.read(devicesControllerProvider).requireValue;

    expect(error, isNull);
    expect(devices.revokedDeviceId, 'device-2');
    expect(data.map((device) => device.id), isNot(contains('device-2')));
  });

  test('revoke re-lists in place without a loading state', () async {
    final devices = FakeDevicesRepository();
    final container = _container(devices);
    await container.read(devicesControllerProvider.future);
    final states = <AsyncValue<List<RelayDevice>>>[];
    container.listen(
      devicesControllerProvider,
      (previous, next) => states.add(next),
    );

    await container.read(devicesControllerProvider.notifier).revoke('device-2');

    expect(states.where((state) => state.isLoading), isEmpty);
    expect(states.last.requireValue.map((device) => device.id), ['device-1']);
  });

  test('revoke failure is returned without changing data', () async {
    final devices = FakeDevicesRepository()
      ..failures['revoke'] = failure(RelayErrorCode.deviceLimit);
    final container = _container(devices);
    await container.read(devicesControllerProvider.future);

    final error = await container
        .read(devicesControllerProvider.notifier)
        .revoke('device-2');

    expect(error?.code, RelayErrorCode.deviceLimit);
    expect(
      container
          .read(devicesControllerProvider)
          .requireValue
          .map((device) => device.id),
      contains('device-2'),
    );
  });

  test('device models expose a label', () {
    expect(
      const RelayDevice(id: 'd', platform: 'ios', name: 'My Phone').label,
      'My Phone',
    );
    expect(const RelayDevice(id: 'd', platform: 'ios').label, 'ios');
  });
}
