import 'package:flutter_test/flutter_test.dart';
import 'package:relay/bridge/generated/api.dart' as bridge;
import 'package:relay/bridge/generated/api/account.dart' as bridge_account;
import 'package:relay/bridge/generated/api/chat.dart' as bridge_chat;
import 'package:relay/bridge/generated/frb_generated.dart';
import 'package:relay/features/chat/data/chat_bridge_api.dart';

import '../../../support/fake_rust_lib_api.dart';

/// Ported from the deleted settings lookup repository (design/12 §6): New chat
/// now owns the handle lookup.
void main() {
  late FakeRustLibApi api;
  const chatApi = FrbChatBridgeApi();

  setUp(() {
    api = FakeRustLibApi();
    RustLib.initMock(api: api);
  });

  tearDown(RustLib.dispose);

  test('lookupUserId maps the bridge user to its id', () async {
    String? asked;
    api.onLookup = ({required handle}) async {
      asked = handle;
      return bridge_account.User(userId: 'u-2', handle: handle);
    };

    expect(await chatApi.lookupUserId('alice'), 'u-2');
    expect(asked, 'alice');
  });

  test('lookupUserId passes not_found through for the repository to map', () {
    api.onLookup = ({required handle}) async {
      throw const bridge.BridgeError(
        code: 'not_found',
        message: 'user not found',
      );
    };

    expect(
      chatApi.lookupUserId('missing'),
      throwsA(
        isA<bridge.BridgeError>().having((e) => e.code, 'code', 'not_found'),
      ),
    );
  });

  test('currentUserId reads whoami', () async {
    api.onWhoami = () async => const bridge_account.Identity(
      userId: 'u-1',
      deviceId: 'd-1',
      sessionId: 's-1',
    );

    expect(await chatApi.currentUserId(), 'u-1');
  });

  test('refreshMyHandle reads /v1/me through account_me', () async {
    api.onMe = () async =>
        const bridge_account.Me(userId: 'u-1', handle: 'asha', email: 'a@x.io');

    expect(await chatApi.refreshMyHandle(), 'asha');
  });

  test('openOutcome reads chat_open_outcome from the bridge', () async {
    api.onChatOpenOutcome = () async => bridge_chat.ChatOpenOutcome(
      recovered: true,
      pendingRestored: BigInt.from(2),
      pendingLost: BigInt.one,
    );

    final outcome = await chatApi.openOutcome();
    expect(outcome.recovered, isTrue);
    expect(outcome.pendingRestored, BigInt.from(2));
    expect(outcome.pendingLost, BigInt.one);
  });
}
