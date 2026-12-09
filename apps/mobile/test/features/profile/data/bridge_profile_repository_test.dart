import 'package:flutter_test/flutter_test.dart';
import 'package:relay/bridge/generated/api.dart' as bridge;
import 'package:relay/bridge/generated/api/account.dart' as bridge_account;
import 'package:relay/bridge/generated/frb_generated.dart';
import 'package:relay/core/errors/relay_failure.dart';
import 'package:relay/features/profile/data/bridge_profile_repository.dart';

import '../../../support/fake_rust_lib_api.dart';

void main() {
  late FakeRustLibApi api;
  const repository = BridgeProfileRepository();

  setUp(() {
    api = FakeRustLibApi();
    RustLib.initMock(api: api);
  });

  tearDown(RustLib.dispose);

  test('me maps the bridge DTO', () async {
    api.onMe = () async => const bridge_account.Me(
      userId: 'u-1',
      handle: 'alice',
      email: 'alice@example.com',
    );

    final me = await repository.me();

    expect(me.userId, 'u-1');
    expect(me.handle, 'alice');
    expect(me.email, 'alice@example.com');
  });

  test('bridge error in me maps to RelayFailure', () async {
    api.onMe = () async {
      throw const bridge.BridgeError(
        code: 'unauthorized',
        message: 'session ended',
      );
    };

    await expectLater(
      repository.me(),
      throwsA(
        isA<RelayFailure>().having(
          (f) => f.code,
          'code',
          RelayErrorCode.unauthorized,
        ),
      ),
    );
  });
}
