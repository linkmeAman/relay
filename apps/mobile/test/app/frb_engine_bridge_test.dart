import 'package:flutter_test/flutter_test.dart';
import 'package:relay/app/frb_engine_bridge.dart';
import 'package:relay/bridge/generated/api.dart' as bridge;
import 'package:relay/bridge/generated/api/account.dart' as bridge_account;
import 'package:relay/bridge/generated/api/engine.dart' as bridge_engine;
import 'package:relay/bridge/generated/frb_generated.dart';
import 'package:relay/core/errors/relay_failure.dart';
import 'package:relay/services/engine/engine_service.dart';
import 'package:relay/services/secure_storage/session_store.dart';

import '../support/fake_rust_lib_api.dart';

class _EngineRustLibApi extends FakeRustLibApi {
  final List<String> calls = [];
  bridge_engine.EngineConfig? lastConfig;
  Stream<bridge_account.SessionEvent>? events;
  bool throwOnStart = false;

  @override
  void crateApiEngineEngineStart({required bridge_engine.EngineConfig config}) {
    calls.add('start');
    lastConfig = config;
    if (throwOnStart) {
      throw const bridge.BridgeError(code: 'invalid_input', message: 'bad url');
    }
  }

  @override
  void crateApiEngineEnginePause() => calls.add('pause');

  @override
  void crateApiEngineEngineResume() => calls.add('resume');

  @override
  void crateApiEngineEngineShutdown() => calls.add('shutdown');

  @override
  Stream<bridge_account.SessionEvent> crateApiAccountSessionStream() => events!;
}

void main() {
  late _EngineRustLibApi api;
  const engineBridge = FrbEngineBridge();

  setUp(() {
    api = _EngineRustLibApi();
    RustLib.initMock(api: api);
  });

  tearDown(RustLib.dispose);

  test('forwards lifecycle calls and maps BridgeError on start', () {
    engineBridge.start(
      serverUrl: 'http://127.0.0.1:8080',
      platform: 'android',
      deviceName: 'Relay Android',
    );
    engineBridge.pause();
    engineBridge.resume();
    engineBridge.shutdown();

    expect(api.calls, ['start', 'pause', 'resume', 'shutdown']);
    expect(api.lastConfig?.serverUrl, 'http://127.0.0.1:8080');
    expect(api.lastConfig?.platform, 'android');
    expect(api.lastConfig?.deviceName, 'Relay Android');

    api.throwOnStart = true;
    expect(
      () => engineBridge.start(serverUrl: 'bad', platform: 'android'),
      throwsA(
        isA<RelayFailure>().having(
          (f) => f.code,
          'code',
          RelayErrorCode.invalidInput,
        ),
      ),
    );
  });

  test('maps sessionStream rotated and signedOut events', () async {
    api.events = Stream.fromIterable([
      const bridge_account.SessionEvent(
        kind: bridge_account.SessionEventKind.signedOut,
      ),
      const bridge_account.SessionEvent(
        kind: bridge_account.SessionEventKind.rotated,
        session: bridge_account.StoredSession(
          userId: 'u-1',
          deviceId: 'd-1',
          sessionId: 's-1',
          refreshToken: 'refresh-1',
        ),
      ),
    ]);

    final mapped = await engineBridge.sessionStream().toList();
    expect(mapped, hasLength(2));
    expect(mapped[0].kind, EngineSessionEventKind.signedOut);
    expect(mapped[0].session, isNull);
    expect(mapped[1].kind, EngineSessionEventKind.rotated);
    expect(
      mapped[1].session,
      const StoredSession(
        userId: 'u-1',
        deviceId: 'd-1',
        sessionId: 's-1',
        refreshToken: 'refresh-1',
      ),
    );
  });
}
