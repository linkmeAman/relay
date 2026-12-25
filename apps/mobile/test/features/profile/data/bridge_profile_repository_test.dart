import 'package:flutter_test/flutter_test.dart';
import 'package:relay/bridge/generated/api.dart' as bridge;
import 'package:relay/bridge/generated/api/account.dart' as bridge_account;
import 'package:relay/bridge/generated/frb_generated.dart';
import 'package:relay/core/errors/relay_failure.dart';
import 'package:relay/features/profile/data/bridge_profile_repository.dart';

import '../../../support/fake_rust_lib_api.dart';

void main() {
  late FakeRustLibApi api;
  final repository = BridgeProfileRepository(
    userId: 'u-1',
    isCurrentAccount: () => true,
  );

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

  Matcher failsWith(RelayErrorCode code) =>
      throwsA(isA<RelayFailure>().having((f) => f.code, 'code', code));

  test('cachedMe maps the bridge DTO', () async {
    api.onMeCached = () async => const bridge_account.Me(
      userId: 'u-1',
      handle: 'alice',
      email: 'alice@example.com',
    );

    final me = await repository.cachedMe();

    expect(me?.userId, 'u-1');
    expect(me?.handle, 'alice');
    expect(me?.email, 'alice@example.com');
  });

  test('cachedMe is null when nothing is saved', () async {
    api.onMeCached = () async => null;

    expect(await repository.cachedMe(), isNull);
  });

  test('bridge error in cachedMe maps to RelayFailure', () async {
    api.onMeCached = () async =>
        throw const bridge.BridgeError(code: 'storage_corrupt', message: '');

    await expectLater(repository.cachedMe(), failsWith(RelayErrorCode.storage));
  });

  test('details of another user are never returned', () async {
    const other = bridge_account.Me(
      userId: 'u-2',
      handle: 'bob',
      email: 'bob@example.com',
    );
    api
      ..onMeCached = (() async => other)
      ..onMe = () async => other;

    expect(await repository.cachedMe(), isNull);
    await expectLater(repository.me(), failsWith(RelayErrorCode.notSignedIn));
  });

  test('without a signed-in user the engine is not asked', () async {
    // The fake throws a null-check error on a call that is not set up.
    final signedOut = BridgeProfileRepository(
      userId: null,
      isCurrentAccount: () => true,
    );

    expect(await signedOut.cachedMe(), isNull);
    await expectLater(signedOut.me(), failsWith(RelayErrorCode.notSignedIn));
  });
}
