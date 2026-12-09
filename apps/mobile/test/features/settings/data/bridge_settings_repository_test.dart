import 'package:flutter_test/flutter_test.dart';
import 'package:relay/bridge/generated/api.dart' as bridge;
import 'package:relay/bridge/generated/api/account.dart' as bridge_account;
import 'package:relay/bridge/generated/frb_generated.dart';
import 'package:relay/core/errors/relay_failure.dart';
import 'package:relay/features/settings/data/bridge_settings_repository.dart';

import '../../../support/fake_rust_lib_api.dart';

void main() {
  late FakeRustLibApi api;
  const repository = BridgeSettingsRepository();

  setUp(() {
    api = FakeRustLibApi();
    RustLib.initMock(api: api);
  });

  tearDown(RustLib.dispose);

  test('technical details map the whoami DTO', () async {
    api.onWhoami = () async => const bridge_account.Identity(
      userId: 'u-1',
      deviceId: 'd-1',
      sessionId: 's-1',
    );

    final details = await repository.technicalDetails();

    expect(details.userId, 'u-1');
    expect(details.deviceId, 'd-1');
    expect(details.sessionId, 's-1');
  });

  test('bridge error in whoami maps to RelayFailure', () async {
    api.onWhoami = () async {
      throw const bridge.BridgeError(
        code: 'not_signed_in',
        message: 'no session',
      );
    };

    await expectLater(
      repository.technicalDetails(),
      throwsA(
        isA<RelayFailure>().having(
          (f) => f.code,
          'code',
          RelayErrorCode.notSignedIn,
        ),
      ),
    );
  });
}
