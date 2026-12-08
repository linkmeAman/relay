import 'package:flutter_test/flutter_test.dart';
import 'package:relay/bridge/generated/api.dart' as bridge;
import 'package:relay/bridge/generated/api/account.dart' as bridge_account;
import 'package:relay/bridge/generated/frb_generated.dart';
import 'package:relay/core/errors/relay_failure.dart';
import 'package:relay/features/settings/data/bridge_account_repository.dart';

import '../../../support/fake_rust_lib_api.dart';

void main() {
  late FakeRustLibApi api;
  const repository = BridgeAccountRepository();

  setUp(() {
    api = FakeRustLibApi();
    RustLib.initMock(api: api);
  });

  tearDown(RustLib.dispose);

  test('whoami, devices, revokeDevice, and lookup map bridge DTOs', () async {
    api.onWhoami = () async => const bridge_account.Identity(
      userId: 'u-1',
      deviceId: 'd-1',
      sessionId: 's-1',
    );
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
    api.onLookup = ({required handle}) async =>
        bridge_account.User(userId: 'u-2', handle: handle);

    final identity = await repository.whoami();
    expect(identity.userId, 'u-1');
    expect(identity.deviceId, 'd-1');
    expect(identity.sessionId, 's-1');

    final devices = await repository.devices();
    expect(devices, hasLength(1));
    expect(devices.first.id, 'd-1');
    expect(devices.first.current, isTrue);
    expect(devices.first.createdAt, DateTime.utc(2026, 12, 8, 10));

    await repository.revokeDevice('d-2');
    expect(revokedId, 'd-2');

    final user = await repository.lookup('alice');
    expect(user.userId, 'u-2');
    expect(user.handle, 'alice');
  });

  test('bridge error in lookup maps to RelayFailure', () async {
    api.onLookup = ({required handle}) async {
      throw const bridge.BridgeError(
        code: 'not_found',
        message: 'user not found',
      );
    };

    await expectLater(
      repository.lookup('missing'),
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
