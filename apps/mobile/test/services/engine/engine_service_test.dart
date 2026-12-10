import 'dart:async';

import 'package:flutter_test/flutter_test.dart';
import 'package:relay/core/errors/relay_failure.dart';
import 'package:relay/services/engine/engine_service.dart';
import 'package:relay/services/secure_storage/session_store.dart';

import '../../support/fakes.dart';

class FakeEngineBridge implements EngineBridge {
  final List<String> calls = [];
  final List<String> startedUrls = [];
  final List<String> startedPlatforms = [];
  final List<String?> startedDeviceNames = [];
  final Set<String> invalidUrls = {};
  StreamController<EngineSessionEvent>? _streamController;

  @override
  Future<void> init() async {
    calls.add('init');
  }

  @override
  void start({
    required String serverUrl,
    required String platform,
    String? deviceName,
  }) {
    calls.add('start:$serverUrl');
    if (invalidUrls.contains(serverUrl)) {
      throw const RelayFailure(RelayErrorCode.invalidInput, 'bad url');
    }
    startedUrls.add(serverUrl);
    startedPlatforms.add(platform);
    startedDeviceNames.add(deviceName);
  }

  @override
  void pause() => calls.add('pause');

  @override
  void resume() => calls.add('resume');

  @override
  void shutdown() {
    calls.add('shutdown');
    _streamController?.close();
    _streamController = null;
  }

  @override
  Stream<EngineSessionEvent> sessionStream() {
    calls.add('sessionStream');
    _streamController = StreamController<EngineSessionEvent>.broadcast();
    return _streamController!.stream;
  }

  void emit(EngineSessionEvent event) {
    _streamController?.add(event);
  }
}

class _GatedSessionStore extends FakeSessionStore {
  Completer<void>? gate;

  @override
  Future<void> writeSession(StoredSession value) async {
    final pending = gate;
    if (pending != null) await pending.future;
    await super.writeSession(value);
  }
}

class _ShutdownGatedBridge extends FakeEngineBridge {
  Completer<void>? stopped;

  @override
  Stream<EngineSessionEvent> sessionStream() {
    stopped = Completer<void>();
    return StreamController<EngineSessionEvent>(onCancel: () => stopped!.future)
        .stream;
  }

  @override
  void shutdown() {
    stopped!.complete();
    super.shutdown();
  }
}

void main() {
  test(
    'server switch stops engine before waiting for stream cancellation',
    () async {
      final bridge = _ShutdownGatedBridge();
      final service = EngineService(
        bridge: bridge,
        sessionStore: FakeSessionStore(),
        platform: 'android',
      );
      await service.ensureStarted('http://first');
      await service
          .ensureStarted('http://second')
          .timeout(const Duration(seconds: 1));
      expect(service.currentServerUrl, 'http://second');
      bridge.shutdown();
      await service.dispose();
    },
  );

  test('ensureStarted initializes once and skips duplicate start', () async {
    final bridge = FakeEngineBridge();
    final store = FakeSessionStore()..serverUrl = 'http://127.0.0.1:8080';
    final service = EngineService(
      bridge: bridge,
      sessionStore: store,
      platform: 'android',
      deviceName: 'Relay Android',
    );
    addTearDown(service.dispose);

    await service.ensureStarted();
    await service.ensureStarted('http://127.0.0.1:8080');

    expect(bridge.calls, [
      'init',
      'start:http://127.0.0.1:8080',
      'sessionStream',
    ]);
    expect(bridge.startedPlatforms, ['android']);
    expect(bridge.startedDeviceNames, ['Relay Android']);
  });

  test(
    'changing server URL shuts down and restarts engine and persists URL',
    () async {
      final bridge = FakeEngineBridge();
      final store = FakeSessionStore()..serverUrl = 'http://127.0.0.1:8080';
      final service = EngineService(
        bridge: bridge,
        sessionStore: store,
        platform: 'android',
        deviceName: 'Relay Android',
      );
      addTearDown(service.dispose);

      await service.ensureStarted();
      await service.ensureStarted('http://192.168.1.10:8080');

      expect(bridge.calls, [
        'init',
        'start:http://127.0.0.1:8080',
        'sessionStream',
        'shutdown',
        'start:http://192.168.1.10:8080',
        'sessionStream',
      ]);
      expect(store.serverUrl, 'http://192.168.1.10:8080');
      expect(service.currentServerUrl, 'http://192.168.1.10:8080');
    },
  );

  test(
    'failed start on new URL clears started state so retry succeeds',
    () async {
      final bridge = FakeEngineBridge()..invalidUrls.add('bad-url');
      final store = FakeSessionStore()..serverUrl = 'http://127.0.0.1:8080';
      final service = EngineService(
        bridge: bridge,
        sessionStore: store,
        platform: 'android',
      );
      addTearDown(service.dispose);

      await service.ensureStarted();
      await expectLater(
        service.ensureStarted('bad-url'),
        throwsA(
          isA<RelayFailure>().having(
            (f) => f.code,
            'code',
            RelayErrorCode.invalidInput,
          ),
        ),
      );
      expect(service.currentServerUrl, isNull);
      expect(store.serverUrl, 'http://127.0.0.1:8080');

      await service.ensureStarted('http://10.0.2.2:8080');
      expect(service.currentServerUrl, 'http://10.0.2.2:8080');
      expect(store.serverUrl, 'http://10.0.2.2:8080');
    },
  );

  test('startup survives an unusable stored server and asks for one', () async {
    for (final storedUrl in ['', 'not a url']) {
      final bridge = FakeEngineBridge();
      bridge.invalidUrls.add(storedUrl);
      final store = FakeSessionStore()..serverUrl = storedUrl;
      final service = EngineService(
        bridge: bridge,
        sessionStore: store,
        platform: 'android',
      );
      addTearDown(service.dispose);

      await service.ensureStarted();

      expect(service.serverConfigured, isFalse);
      expect(service.currentServerUrl, isNull);
      expect(bridge.startedUrls, isEmpty);
    }
  });

  test('a rotation is stored with the server that issued it', () async {
    final bridge = FakeEngineBridge();
    final store = FakeSessionStore()..serverUrl = 'http://10.0.2.2:8080';
    final service = EngineService(
      bridge: bridge,
      sessionStore: store,
      platform: 'android',
    );
    addTearDown(service.dispose);
    await service.ensureStarted();

    bridge.emit(EngineSessionEvent.rotated(sampleSession()));
    await Future<void>.delayed(Duration.zero);
    await service.flushEvents();

    expect(store.session?.serverUrl, 'http://10.0.2.2:8080');
  });

  test('sessionStream ignores initial signedOut, saves rotations, and notifies active sign-out', () async {
    final bridge = FakeEngineBridge();
    final stored = sampleSession(refreshToken: 'initial-refresh');
    final store = FakeSessionStore()..session = stored;
    final service = EngineService(
      bridge: bridge,
      sessionStore: store,
      platform: 'android',
    );
    addTearDown(service.dispose);

    var signOuts = 0;
    final sub = service.signedOutStream.listen((_) => signOuts += 1);
    addTearDown(sub.cancel);

    await service.ensureStarted();

    // Initial watch state on a fresh AccountService must not wipe stored creds.
    bridge.emit(const EngineSessionEvent.signedOut());
    await Future<void>.delayed(Duration.zero);
    await service.flushEvents();
    expect(store.session, stored);
    expect(signOuts, 0);

    // Rotation persists new StoredSession.
    final rotated = sampleSession(refreshToken: 'rotated-refresh');
    bridge.emit(EngineSessionEvent.rotated(rotated));
    await Future<void>.delayed(Duration.zero);
    await service.flushEvents();
    expect(store.session, rotated);

    // Active sign-out clears storage and notifies listeners.
    bridge.emit(const EngineSessionEvent.signedOut());
    await Future<void>.delayed(Duration.zero);
    await service.flushEvents();
    expect(store.session, isNull);
    expect(signOuts, 1);
  });

  test('queued rotation from old stream is discarded after restart', () async {
    final bridge = FakeEngineBridge();
    final gate = Completer<void>();
    final store = _GatedSessionStore()
      ..serverUrl = 'http://127.0.0.1:8080'
      ..gate = gate;
    final service = EngineService(
      bridge: bridge,
      sessionStore: store,
      platform: 'android',
    );
    addTearDown(service.dispose);
    await service.ensureStarted();

    final first = sampleSession(refreshToken: 'first-refresh');
    final stale = sampleSession(refreshToken: 'stale-refresh');
    bridge.emit(EngineSessionEvent.rotated(first));
    await Future<void>.delayed(Duration.zero);
    // The first rotation is in flight in writeSession; queue a second one
    // behind it, then restart onto another server.
    bridge.emit(EngineSessionEvent.rotated(stale));
    await Future<void>.delayed(Duration.zero);
    await service.ensureStarted('http://192.168.1.10:8080');
    gate.complete();
    await service.flushEvents();

    expect(store.session?.refreshToken, first.refreshToken);
    expect(store.session?.serverUrl, 'http://127.0.0.1:8080');
  });

  test('pause and resume guard duplicate transitions', () async {
    final bridge = FakeEngineBridge();
    final service = EngineService(
      bridge: bridge,
      sessionStore: FakeSessionStore(),
      platform: 'android',
    );
    addTearDown(service.dispose);

    // Before start, pause/resume are no-ops.
    service.pause();
    service.resume();
    expect(bridge.calls, isEmpty);

    await service.ensureStarted();
    service.pause();
    service.pause();
    service.resume();
    service.resume();

    expect(bridge.calls, [
      'init',
      'start:http://127.0.0.1:8080',
      'sessionStream',
      'pause',
      'resume',
    ]);
  });
}
