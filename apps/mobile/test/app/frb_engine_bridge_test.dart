import 'dart:async';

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
import '../support/fakes.dart';

class _MockInitFrbEngineBridge extends FrbEngineBridge {
  const _MockInitFrbEngineBridge();

  @override
  Future<void> init() async {}
}

class _EngineRustLibApi extends FakeRustLibApi {
  final List<String> calls = [];
  final List<String> startedUrls = [];
  final List<StreamController<bridge_account.SessionEvent>> _controllers = [];
  bridge_engine.EngineConfig? lastConfig;
  Stream<bridge_account.SessionEvent>? events;
  bool throwOnStart = false;
  bool throwOnBeginShutdown = false;
  bool throwOnShutdownStatus = false;
  bool holdShutdown = false;
  bridge_engine.ShutdownStatus status = bridge_engine.ShutdownStatus.done;

  @override
  void crateApiEngineEngineStart({required bridge_engine.EngineConfig config}) {
    calls.add('start');
    lastConfig = config;
    if (throwOnStart) {
      throw const bridge.BridgeError(code: 'invalid_input', message: 'bad url');
    }
    if (holdShutdown &&
        (status == bridge_engine.ShutdownStatus.running ||
            status == bridge_engine.ShutdownStatus.failed)) {
      throw const bridge.BridgeError(
        code: 'invalid_state',
        message: 'shutdown not done',
      );
    }
    if (holdShutdown) {
      status = bridge_engine.ShutdownStatus.none;
    }
    startedUrls.add(config.serverUrl);
  }

  @override
  void crateApiEngineEnginePause() => calls.add('pause');

  @override
  void crateApiEngineEngineResume() => calls.add('resume');

  @override
  void crateApiEngineEngineBeginShutdown() {
    calls.add('begin_shutdown');
    if (throwOnBeginShutdown) {
      throw const bridge.BridgeError(code: 'internal', message: 'spawn failed');
    }
    for (final controller in _controllers) {
      unawaited(controller.close());
    }
    _controllers.clear();
    if (holdShutdown) {
      status = bridge_engine.ShutdownStatus.running;
    }
  }

  @override
  bridge_engine.ShutdownStatus crateApiEngineEngineShutdownStatus() {
    calls.add('shutdown_status');
    if (throwOnShutdownStatus) {
      throw const bridge.BridgeError(
        code: 'internal',
        message: 'status failed',
      );
    }
    return status;
  }

  @override
  Stream<bridge_account.SessionEvent> crateApiAccountSessionStream() {
    if (events != null) return events!;
    final controller =
        StreamController<bridge_account.SessionEvent>.broadcast();
    _controllers.add(controller);
    scheduleMicrotask(() {
      if (!controller.isClosed) {
        controller.add(
          const bridge_account.SessionEvent(
            kind: bridge_account.SessionEventKind.signedOut,
          ),
        );
      }
    });
    return controller.stream;
  }

  void disposeStreams() {
    for (final controller in _controllers) {
      unawaited(controller.close());
    }
    _controllers.clear();
  }
}

void main() {
  late _EngineRustLibApi api;
  const engineBridge = FrbEngineBridge();

  setUp(() {
    api = _EngineRustLibApi();
    RustLib.initMock(api: api);
  });

  tearDown(() {
    api.disposeStreams();
    RustLib.dispose();
  });

  test('forwards lifecycle calls and maps BridgeError on start', () async {
    engineBridge.start(
      serverUrl: 'http://127.0.0.1:8080',
      platform: 'android',
      deviceName: 'Relay Android',
    );
    engineBridge.pause();
    engineBridge.resume();
    await engineBridge.shutdown();

    expect(api.calls, [
      'start',
      'pause',
      'resume',
      'begin_shutdown',
      'shutdown_status',
    ]);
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

  test('shutdownStatus maps all native variants and BridgeError', () async {
    for (final (native, expected) in [
      (bridge_engine.ShutdownStatus.none, EngineShutdownStatus.none),
      (bridge_engine.ShutdownStatus.running, EngineShutdownStatus.running),
      (bridge_engine.ShutdownStatus.done, EngineShutdownStatus.done),
      (bridge_engine.ShutdownStatus.failed, EngineShutdownStatus.failed),
    ]) {
      api.status = native;
      expect(engineBridge.shutdownStatus(), expected);
    }

    api.throwOnShutdownStatus = true;
    expect(
      engineBridge.shutdownStatus,
      throwsA(
        isA<RelayFailure>().having(
          (f) => f.code,
          'code',
          RelayErrorCode.internal,
        ),
      ),
    );
    await expectLater(
      engineBridge.waitForShutdown(),
      throwsA(
        isA<RelayFailure>().having(
          (f) => f.code,
          'code',
          RelayErrorCode.internal,
        ),
      ),
    );

    api.throwOnShutdownStatus = false;
    api.throwOnBeginShutdown = true;
    final callsBefore = api.calls.length;
    await expectLater(
      engineBridge.shutdown(),
      throwsA(
        isA<RelayFailure>().having(
          (f) => f.code,
          'code',
          RelayErrorCode.internal,
        ),
      ),
    );
    expect(api.calls.sublist(callsBefore), ['begin_shutdown']);
  });

  testWidgets(
    'shutdown polls every 50 ms while the event loop runs and completes on done',
    (tester) async {
      api.status = bridge_engine.ShutdownStatus.running;
      var completed = false;
      Object? failure;
      unawaited(
        engineBridge.shutdown().then(
          (_) => completed = true,
          onError: (Object error) => failure = error,
        ),
      );

      var timerFired = false;
      Timer(const Duration(milliseconds: 25), () => timerFired = true);

      await tester.pump(const Duration(milliseconds: 25));
      expect(timerFired, isTrue);
      expect(completed, isFalse);

      await tester.pump(const Duration(milliseconds: 25));
      expect(api.calls.where((c) => c == 'shutdown_status'), hasLength(2));
      expect(completed, isFalse);

      api.status = bridge_engine.ShutdownStatus.done;
      await tester.pump(const Duration(milliseconds: 50));
      expect(failure, isNull);
      expect(completed, isTrue);
    },
  );

  testWidgets(
    'shutdown throws RelayFailure after 8 s limit while engine keeps cleaning up',
    (tester) async {
      api.status = bridge_engine.ShutdownStatus.running;
      Object? failure;
      unawaited(
        engineBridge.shutdown().then(
          (_) {},
          onError: (Object error) => failure = error,
        ),
      );

      await tester.pump(
        FrbEngineBridge.shutdownLimit - const Duration(milliseconds: 50),
      );
      expect(failure, isNull);

      await tester.pump(const Duration(milliseconds: 50));
      expect(
        failure,
        isA<RelayFailure>().having(
          (f) => f.code,
          'code',
          RelayErrorCode.internal,
        ),
      );
      expect(api.status, bridge_engine.ShutdownStatus.running);
    },
  );

  testWidgets('shutdown and waitForShutdown throw RelayFailure on failed', (
    tester,
  ) async {
    api.status = bridge_engine.ShutdownStatus.running;
    Object? failure;
    unawaited(
      engineBridge.shutdown().then(
        (_) {},
        onError: (Object error) => failure = error,
      ),
    );
    await tester.pump(const Duration(milliseconds: 50));
    expect(failure, isNull);

    api.status = bridge_engine.ShutdownStatus.failed;
    await tester.pump(const Duration(milliseconds: 50));
    expect(
      failure,
      isA<RelayFailure>().having(
        (f) => f.code,
        'code',
        RelayErrorCode.internal,
      ),
    );

    api.status = bridge_engine.ShutdownStatus.none;
    await engineBridge.waitForShutdown();

    api.status = bridge_engine.ShutdownStatus.running;
    var waited = false;
    unawaited(engineBridge.waitForShutdown().then((_) => waited = true));
    await tester.pump(const Duration(milliseconds: 50));
    expect(waited, isFalse);
    api.status = bridge_engine.ShutdownStatus.done;
    await tester.pump(const Duration(milliseconds: 50));
    expect(waited, isTrue);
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

  testWidgets(
    'EngineService over FrbEngineBridge times out at 8 s and retries asked server after done',
    (tester) async {
      api.holdShutdown = true;
      final store = FakeSessionStore()..serverUrl = 'http://first';
      final service = EngineService(
        bridge: const _MockInitFrbEngineBridge(),
        sessionStore: store,
        platform: 'android',
      );
      addTearDown(service.dispose);

      var startedFirst = false;
      unawaited(service.ensureStarted().then((_) => startedFirst = true));
      await tester.pump();
      expect(startedFirst, isTrue);
      expect(service.currentServerUrl, 'http://first');

      Object? switchError;
      unawaited(
        service
            .ensureStarted('http://second')
            .then((_) {}, onError: (Object error) => switchError = error),
      );
      await tester.pump();
      expect(api.status, bridge_engine.ShutdownStatus.running);
      expect(api.startedUrls, ['http://first']);

      await tester.pump(
        FrbEngineBridge.shutdownLimit - const Duration(milliseconds: 50),
      );
      expect(switchError, isNull);

      await tester.pump(const Duration(milliseconds: 50));
      expect(
        switchError,
        isA<RelayFailure>().having(
          (f) => f.code,
          'code',
          RelayErrorCode.internal,
        ),
      );
      expect(service.currentServerUrl, isNull);
      expect(api.startedUrls, ['http://first']);
      expect(store.serverUrl, 'http://first');

      api.status = bridge_engine.ShutdownStatus.done;
      var retried = false;
      unawaited(
        service.ensureStarted('http://second').then((_) => retried = true),
      );
      await tester.pump();
      expect(retried, isTrue);
      expect(service.currentServerUrl, 'http://second');
      expect(api.startedUrls, ['http://first', 'http://second']);
      expect(store.serverUrl, 'http://second');
    },
  );
}
