import 'package:flutter_test/flutter_test.dart';
import 'package:relay/bridge/generated/api.dart' as bridge;
import 'package:relay/bridge/generated/api/account.dart' as bridge_account;
import 'package:relay/bridge/generated/frb_generated.dart';
import 'package:relay/core/errors/relay_failure.dart';
import 'package:relay/features/devices/data/bridge_devices_repository.dart';

import '../../../support/fake_rust_lib_api.dart';

void main() {
  late FakeRustLibApi api;
  const repository = BridgeDevicesRepository();

  setUp(() {
    api = FakeRustLibApi();
    RustLib.initMock(api: api);
  });

  tearDown(RustLib.dispose);

  test('list and revoke map bridge DTOs', () async {
    api.onListDevices = () async => [
      const bridge_account.Device(
        id: 'd-1',
        platform: 'android',
        name: 'Relay Android',
        createdAt: '2026-12-08T10:00:00Z',
        lastSeenAt: '2026-12-08T10:05:00Z',
        current: true,
      ),
    ];
    String? revokedId;
    api.onRevokeDevice = ({required id}) async => revokedId = id;

    final devices = await repository.list();
    expect(devices, hasLength(1));
    expect(devices.first.id, 'd-1');
    expect(devices.first.current, isTrue);
    expect(devices.first.createdAt, DateTime.utc(2026, 12, 8, 10));
    expect(devices.first.lastSeenAt, DateTime.utc(2026, 12, 8, 10, 5));

    await repository.revoke('d-2');
    expect(revokedId, 'd-2');
  });

  test('bridge error in revoke maps to RelayFailure', () async {
    api.onRevokeDevice = ({required id}) async {
      throw const bridge.BridgeError(
        code: 'not_found',
        message: 'device not found',
      );
    };

    await expectLater(
      repository.revoke('missing'),
      throwsA(
        isA<RelayFailure>().having(
          (f) => f.code,
          'code',
          RelayErrorCode.notFound,
        ),
      ),
    );
  });
}
