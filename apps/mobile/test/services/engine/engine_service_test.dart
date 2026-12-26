import 'dart:async';

import 'package:flutter_test/flutter_test.dart';
import 'package:relay/core/errors/relay_failure.dart';
import 'package:relay/services/engine/engine_service.dart';
import 'package:relay/services/secure_storage/session_store.dart';

import '../../support/fakes.dart';

/// The lifecycle states of the Rust engine that decide which calls it accepts.
enum FakeEngineState { stopped, running, paused }

/// Models the one engine of the process (CE-005, CE-009, CE-010): it keeps its
/// state, configuration and session when a second [EngineService] attaches,
/// and refuses a call in the wrong state with the code the bridge gives.
class FakeEngineBridge implements EngineBridge {
  /// The calls the engine accepted, plus every `start`; see [refusedCalls].
  final List<String> calls = [];

  /// `start`, `pause` and `resume` calls refused in the engine's state.
  final List<String> refusedCalls = [];

  /// Thrown by the next `pause` or `resume` when set.
  RelayFailure? lifecycleFailure;
  FakeEngineState state = FakeEngineState.stopped;
  (String, String, String?)? _config;
  final List<String> startedUrls = [];
  final List<String> startedPlatforms = [];
  final List<String?> startedDeviceNames = [];
  final Set<String> invalidUrls = {};
  Completer<void>? initialReadGate;
  Completer<void>? shutdownGate;
  Completer<void>? shutdownEntered;
  Completer<void>? waitForShutdownGate;
  Completer<void>? waitForShutdownEntered;
  Future<void> Function()? onSessionCancel;
  RelayFailure? shutdownFailure;
  bool failBeginShutdown = false;
  bool stayRunningOnShutdownFailure = false;
  EngineShutdownStatus currentShutdownStatus = EngineShutdownStatus.none;
  int sessionCancellations = 0;
  StreamController<EngineSessionEvent>? _streamController;
  EngineSessionEvent _currentState = const EngineSessionEvent.signedOut();
  bool _readingState = false;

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
    final config = (serverUrl, platform, deviceName);
    if (state != FakeEngineState.stopped) {
      // The same configuration reattaches and changes nothing.
      if (config == _config) return;
      _refuse('start:$serverUrl');
    }
    state = FakeEngineState.running;
    _config = config;
    currentShutdownStatus = EngineShutdownStatus.none;
    startedUrls.add(serverUrl);
    startedPlatforms.add(platform);
    startedDeviceNames.add(deviceName);
    _currentState = const EngineSessionEvent.signedOut();
  }

  Never _refuse(String call) {
    refusedCalls.add(call);
    throw const RelayFailure(RelayErrorCode.invalidInput, 'invalid state');
  }

  void _transition(String call, FakeEngineState from, FakeEngineState to) {
    final failure = lifecycleFailure;
    lifecycleFailure = null;
    if (failure != null) throw failure;
    if (state != from) _refuse(call);
    calls.add(call);
    state = to;
  }

  @override
  void pause() =>
      _transition('pause', FakeEngineState.running, FakeEngineState.paused);

  @override
  void resume() =>
      _transition('resume', FakeEngineState.paused, FakeEngineState.running);

  @override
  EngineShutdownStatus shutdownStatus() => currentShutdownStatus;

  @override
  Future<void> waitForShutdown() {
    calls.add('waitForShutdown');
    final entered = waitForShutdownEntered;
    if (entered != null && !entered.isCompleted) entered.complete();
    if (currentShutdownStatus == EngineShutdownStatus.none ||
        currentShutdownStatus == EngineShutdownStatus.done) {
      return Future<void>.value();
    }
    if (currentShutdownStatus == EngineShutdownStatus.failed) {
      return Future<void>.error(
        shutdownFailure ?? const RelayFailure(RelayErrorCode.internal),
      );
    }
    final gate = waitForShutdownGate ?? shutdownGate;
    if (gate == null) {
      return Future<void>.error(
        shutdownFailure ?? const RelayFailure(RelayErrorCode.internal),
      );
    }
    return gate.future.then((_) {
      if (currentShutdownStatus == EngineShutdownStatus.running ||
          currentShutdownStatus == EngineShutdownStatus.failed) {
        throw shutdownFailure ?? const RelayFailure(RelayErrorCode.internal);
      }
    });
  }

  @override
  Future<void> shutdown() {
    calls.add('shutdown');
    final entered = shutdownEntered;
    if (entered != null && !entered.isCompleted) entered.complete();
    if (failBeginShutdown) {
      return Future<void>.error(
        shutdownFailure ?? const RelayFailure(RelayErrorCode.internal),
      );
    }
    _streamController?.close();
    _streamController = null;
    final gate = shutdownGate;
    if (gate == null) {
      state = FakeEngineState.stopped;
      _config = null;
      if (shutdownFailure != null) {
        currentShutdownStatus = stayRunningOnShutdownFailure
            ? EngineShutdownStatus.running
            : EngineShutdownStatus.failed;
        return Future<void>.error(shutdownFailure!);
      }
      currentShutdownStatus = EngineShutdownStatus.done;
      return Future<void>.value();
    }
    currentShutdownStatus = EngineShutdownStatus.running;
    return gate.future.then(
      (_) {
        if (shutdownFailure != null) {
          currentShutdownStatus = stayRunningOnShutdownFailure
              ? EngineShutdownStatus.running
              : EngineShutdownStatus.failed;
          if (!stayRunningOnShutdownFailure) {
            state = FakeEngineState.stopped;
            _config = null;
          }
          throw shutdownFailure!;
        }
        state = FakeEngineState.stopped;
        _config = null;
        currentShutdownStatus = EngineShutdownStatus.done;
      },
      onError: (Object error) {
        currentShutdownStatus = stayRunningOnShutdownFailure
            ? EngineShutdownStatus.running
            : EngineShutdownStatus.failed;
        if (!stayRunningOnShutdownFailure) {
          state = FakeEngineState.stopped;
          _config = null;
        }
        throw error;
      },
    );
  }

  void completePendingShutdown() {
    state = FakeEngineState.stopped;
    _config = null;
    currentShutdownStatus = EngineShutdownStatus.done;
    if (shutdownGate != null && !shutdownGate!.isCompleted) {
      shutdownGate!.complete();
    }
    if (waitForShutdownGate != null && !waitForShutdownGate!.isCompleted) {
      waitForShutdownGate!.complete();
    }
  }

  @override
  Stream<EngineSessionEvent> sessionStream() {
    calls.add('sessionStream');
    _readingState = false;
    _streamController = StreamController<EngineSessionEvent>.broadcast(
      onCancel: () {
        sessionCancellations += 1;
        return onSessionCancel?.call();
      },
    );
    final controller = _streamController!;
    final gate = initialReadGate;
    scheduleMicrotask(() async {
      if (gate != null) await gate.future;
      if (!controller.isClosed) {
        _readingState = true;
        controller.add(_currentState);
      }
    });
    return _streamController!.stream;
  }

  void emit(EngineSessionEvent event) {
    _currentState = event;
    if (_readingState) _streamController?.add(event);
  }
}

class _GatedSessionStore extends FakeSessionStore {
  Completer<void>? gate;
  Completer<void>? writeEntered;

  @override
  Future<void> writeSession(StoredSession value) async {
    final entered = writeEntered;
    if (entered != null && !entered.isCompleted) entered.complete();
    final pending = gate;
    if (pending != null) await pending.future;
    await super.writeSession(value);
  }
}

/// Holds or fails the write of a new server address.
class _ServerUrlStore extends FakeSessionStore {
  Completer<void>? writeGate;
  bool failWrites = false;

  @override
  Future<void> writeServerUrl(String value) async {
    await writeGate?.future;
    if (failWrites) throw StateError('storage');
    await super.writeServerUrl(value);
  }
}

class _ShutdownGatedBridge extends FakeEngineBridge {
  Completer<void>? stopped;

  @override
  Stream<EngineSessionEvent> sessionStream() {
    stopped = Completer<void>();
    final controller = StreamController<EngineSessionEvent>(
      onCancel: () => stopped!.future,
    );
    controller.add(const EngineSessionEvent.signedOut());
    return controller.stream;
  }

  @override
  Future<void> shutdown() {
    stopped!.complete();
    return super.shutdown();
  }
}

/// Holds the cancellation of the session stream, which a restart waits for
/// between stopping the engine and starting it again.
class _GatedCancelBridge extends FakeEngineBridge {
  Completer<void>? cancelGate;

  @override
  Stream<EngineSessionEvent> sessionStream() {
    final controller = StreamController<EngineSessionEvent>(
      onCancel: () => cancelGate?.future,
    );
    controller.add(const EngineSessionEvent.signedOut());
    return controller.stream;
  }
}

/// A store whose session writes and deletes can fail or gate, as a locked
/// keystore can.
class FailingSessionStore extends FakeSessionStore {
  bool failWrites = false;
  bool failClears = false;
  int failedWrites = 0;
  int clearAttempts = 0;
  Completer<void>? clearGate;

  @override
  Future<void> writeSession(StoredSession value) async {
    if (failWrites) {
      failedWrites += 1;
      throw StateError('keystore write failed');
    }
    await super.writeSession(value);
  }

  @override
  Future<void> clearSession() async {
    clearAttempts += 1;
    final gate = clearGate;
    clearGate = null;
    if (gate != null) await gate.future;
    if (failClears) throw StateError('keystore delete failed');
    await super.clearSession();
  }
}

/// A store whose session deletes fail while [failClears] is set, as a locked
/// keystore can.
class _FailingClearStore extends FakeSessionStore {
  bool failClears = false;
  int clearAttempts = 0;

  @override
  Future<void> clearSession() async {
    clearAttempts += 1;
    if (failClears) throw StateError('keystore delete failed');
    await super.clearSession();
  }
}

/// Emits [event] from the engine and waits until the service handled it.
Future<void> _deliver(
  FakeEngineBridge bridge,
  EngineService service,
  EngineSessionEvent event,
) async {
  bridge.emit(event);
  await Future<void>.delayed(Duration.zero);
  await service.flushEvents();
  await Future<void>.delayed(Duration.zero);
}

void main() {
  testWidgets('silent initial stream times out, cancels, and permits retry', (
    tester,
  ) async {
    final silent = Completer<void>();
    final bridge = FakeEngineBridge()..initialReadGate = silent;
    final service = EngineService(
      bridge: bridge,
      sessionStore: FakeSessionStore(),
      platform: 'android',
      readinessTimeout: const Duration(seconds: 1),
    );
    addTearDown(service.dispose);
    Object? startError;
    unawaited(
      service.ensureStarted().then(
        (_) {},
        onError: (Object error) => startError = error,
      ),
    );
    await tester.pump();
    expect(service.currentServerUrl, isNotNull);
    expect(bridge.sessionCancellations, 0);
    await tester.pump(const Duration(seconds: 1));
    await tester.pump();
    expect(startError, isA<TimeoutException>());
    expect(service.currentServerUrl, isNull);
    expect(bridge.sessionCancellations, 1);
    expect(bridge.calls, contains('shutdown'));

    bridge.initialReadGate = null;
    await service.ensureStarted();
    silent.complete();
    await tester.pump();
    expect(service.currentServerUrl, 'http://127.0.0.1:8080');
    expect(bridge.startedUrls, hasLength(2));
    expect(service.signOutCount, 0);
  });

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

  test('a repeated start finishes a failed address write and attaches the listener', () async {
    const saved = 'http://127.0.0.1:8080';
    final bridge = FakeEngineBridge();
    final store = _ServerUrlStore()..failWrites = true;
    final service = EngineService(
      bridge: bridge,
      sessionStore: store,
      platform: 'android',
    );
    addTearDown(service.dispose);

    await expectLater(service.ensureStarted(saved), throwsStateError);
    expect(bridge.calls, isNot(contains('sessionStream')));
    store.failWrites = false;
    await service.ensureStarted(saved);
    expect(store.serverUrl, saved);
    expect(bridge.startedUrls, [saved]);
    expect(bridge.calls, contains('sessionStream'));
    await _deliver(
      bridge,
      service,
      EngineSessionEvent.rotated(sampleSession()),
    );
    expect(store.session?.serverUrl, saved);
    expect(store.writeCalls, 1);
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
    expect(bridge.state, FakeEngineState.paused);
    service.resume();
    service.resume();
    expect(bridge.state, FakeEngineState.running);

    expect(bridge.calls, [
      'init',
      'start:http://127.0.0.1:8080',
      'sessionStream',
      'pause',
      'resume',
    ]);
  });

  group('the engine alone knows whether it is paused (CE-009, CE-047)', () {
    const url = 'http://127.0.0.1:8080';
    late FakeEngineBridge bridge;

    EngineService newService({
      String serverUrl = url,
      EngineBridge? engineBridge,
      FakeSessionStore? store,
    }) {
      final service = EngineService(
        bridge: engineBridge ?? bridge,
        sessionStore: (store ?? FakeSessionStore())..serverUrl = serverUrl,
        platform: 'android',
      );
      addTearDown(service.dispose);
      return service;
    }

    /// Android Back: the activity and its service go, the engine stays paused.
    Future<void> leaveWithBack() async {
      final first = newService();
      await first.ensureStarted();
      first.pause();
      await first.dispose();
      expect(bridge.state, FakeEngineState.paused);
    }

    setUp(() => bridge = FakeEngineBridge());

    test('a new service resumes the engine an earlier one paused', () async {
      await leaveWithBack();
      final service = newService();
      await service.ensureStarted();
      // Attaching never resumes: the app may be in the background.
      expect(bridge.state, FakeEngineState.paused);

      service.resume();
      expect(bridge.state, FakeEngineState.running);

      for (var round = 0; round < 2; round++) {
        service.pause();
        expect(bridge.state, FakeEngineState.paused);
        service.resume();
        expect(bridge.state, FakeEngineState.running);
      }

      await service.ensureStarted('http://192.168.1.10:8080');
      expect(bridge.state, FakeEngineState.running);
      service.pause();
      expect(bridge.state, FakeEngineState.paused);
      service.resume();
      expect(bridge.state, FakeEngineState.running);
    });

    test('a refused pause leaves the service able to resume', () async {
      await leaveWithBack();
      final service = newService();
      await service.ensureStarted();

      service.pause();
      expect(bridge.refusedCalls, ['pause']);
      expect(bridge.state, FakeEngineState.paused);

      service.resume();
      expect(bridge.state, FakeEngineState.running);
    });

    test('a resume before the start does not resume while attaching', () async {
      await leaveWithBack();
      final service = newService()..resume();
      await service.ensureStarted();
      expect(bridge.state, FakeEngineState.paused);

      service.resume();
      expect(bridge.state, FakeEngineState.running);
    });

    test('a new service with another server is refused', () async {
      await leaveWithBack();
      const other = 'http://192.168.1.10:8080';
      final service = newService(serverUrl: other);

      // The stored address is refused like any unusable one.
      await service.ensureStarted();
      expect(service.serverConfigured, isFalse);
      await expectLater(
        service.ensureStarted(other),
        throwsA(
          isA<RelayFailure>().having(
            (f) => f.code,
            'code',
            RelayErrorCode.invalidInput,
          ),
        ),
      );

      // The unknown engine is neither stopped nor moved to the other server.
      expect(bridge.refusedCalls, ['start:$other', 'start:$other']);
      expect(bridge.calls, isNot(contains('shutdown')));
      expect(bridge.startedUrls, [url]);
      expect(bridge.state, FakeEngineState.paused);
    });

    test('failures other than a wrong state surface', () async {
      final service = newService();
      await service.ensureStarted();
      final internal = throwsA(
        isA<RelayFailure>().having(
          (f) => f.code,
          'code',
          RelayErrorCode.internal,
        ),
      );

      bridge.lifecycleFailure = const RelayFailure(RelayErrorCode.internal);
      expect(service.pause, internal);
      service.pause();
      expect(bridge.state, FakeEngineState.paused);

      bridge.lifecycleFailure = const RelayFailure(RelayErrorCode.internal);
      expect(service.resume, internal);
      service.resume();
      expect(bridge.state, FakeEngineState.running);
    });

    for (final (name, restart) in [
      (
        'a server switch',
        (EngineService service) =>
            service.ensureStarted('http://192.168.1.10:8080'),
      ),
      (
        'ending the local session',
        (EngineService service) => service.endLocalSession(),
      ),
    ]) {
      /// Starts [restart] and returns once the old engine is stopped and the
      /// new one is not started.
      Future<(EngineService, Future<void>, Completer<void>)> midRestart({
        bool pausedBefore = false,
      }) async {
        final gated = _GatedCancelBridge();
        bridge = gated;
        final service = newService();
        await service.ensureStarted();
        if (pausedBefore) service.pause();
        final cancelled = gated.cancelGate = Completer<void>();
        final done = restart(service);
        await Future<void>.delayed(Duration.zero);
        expect(bridge.state, FakeEngineState.stopped);
        expect(service.currentServerUrl, isNull);
        return (service, done, cancelled);
      }

      test('a pause during $name holds after the start', () async {
        final (service, done, cancelled) = await midRestart();
        service.pause();
        cancelled.complete();
        await done;
        expect(bridge.state, FakeEngineState.paused);

        service.resume();
        expect(bridge.state, FakeEngineState.running);
      });

      test('a pause before $name holds after the start', () async {
        final (service, done, cancelled) = await midRestart(pausedBefore: true);
        cancelled.complete();
        await done;
        expect(bridge.state, FakeEngineState.paused);

        service.resume();
        expect(bridge.state, FakeEngineState.running);
      });

      test('a resume during $name leaves the engine running', () async {
        final (service, done, cancelled) = await midRestart(pausedBefore: true);
        service.resume();
        cancelled.complete();
        await done;
        expect(bridge.state, FakeEngineState.running);
      });
    }

    for (final failing in [true, false]) {
      final write = failing ? 'failing' : 'slow';
      test(
        'a pause during a server switch survives a $write address write',
        () async {
          final gated = _GatedCancelBridge();
          bridge = gated;
          final store = _ServerUrlStore();
          final service = newService(store: store);
          await service.ensureStarted();
          final cancelled = gated.cancelGate = Completer<void>();
          final written = store.writeGate = Completer<void>();
          store.failWrites = failing;

          final done = service.ensureStarted('http://192.168.1.10:8080');
          await Future<void>.delayed(Duration.zero);
          expect(bridge.state, FakeEngineState.stopped);
          service.pause();
          cancelled.complete();
          if (!failing) {
            // The engine does not run in the background while storage waits.
            await Future<void>.delayed(Duration.zero);
            expect(bridge.startedUrls.last, 'http://192.168.1.10:8080');
            expect(bridge.state, FakeEngineState.paused);
          }
          written.complete();
          await (failing ? expectLater(done, throwsStateError) : done);
          expect(bridge.state, FakeEngineState.paused);

          service.resume();
          expect(bridge.state, FakeEngineState.running);
        },
      );
    }
  });

  group('a rotated session secure storage refuses is not swallowed (F8)', () {
    late FakeEngineBridge bridge;
    late FailingSessionStore store;
    late EngineService service;
    late List<Duration> waits;
    late List<bool> reports;

    /// Holds a write sequence between two attempts while set.
    Completer<void>? delayGate;
    const sequence = 4; // The first write and its three retries.

    /// The app leaves and returns [times] times without waiting for storage.
    void reopen({int times = 1}) {
      for (var i = 0; i < times; i++) {
        service.pause();
        service.resume();
        // The signed-in listener can ask again right after the observer.
        service.resume();
      }
    }

    Future<void> rotate(StoredSession session) async {
      bridge.emit(EngineSessionEvent.rotated(session));
      await Future<void>.delayed(Duration.zero);
      await service.flushEvents();
      await Future<void>.delayed(Duration.zero);
    }

    setUp(() async {
      bridge = FakeEngineBridge();
      store = FailingSessionStore()
        ..serverUrl = 'http://127.0.0.1:8080'
        ..session = sampleSession(refreshToken: 'stored-refresh');
      waits = [];
      reports = [];
      delayGate = null;
      service = EngineService(
        bridge: bridge,
        sessionStore: store,
        platform: 'android',
        retryDelay: (delay) async {
          waits.add(delay);
          await delayGate?.future;
        },
      );
      addTearDown(service.dispose);
      final sub = service.credentialsUnsavedStream.listen(reports.add);
      addTearDown(sub.cancel);
      await service.ensureStarted();
    });

    test('retries, drops the stale copy and reports the failure', () async {
      store.failWrites = true;

      await rotate(sampleSession(refreshToken: 'rotated-1'));

      expect(store.failedWrites, EngineService.persistRetryDelays.length + 1);
      expect(waits, EngineService.persistRetryDelays);
      // The used token must not be replayed on the next start.
      expect(store.session, isNull);
      expect(service.credentialsUnsaved, isTrue);
      expect(reports, [true]);
    });

    test('keeps the newest session and writes it once storage works', () async {
      store.failWrites = true;
      await rotate(sampleSession(refreshToken: 'rotated-1'));
      await rotate(sampleSession(refreshToken: 'rotated-2'));
      expect(service.credentialsUnsaved, isTrue);

      store.failWrites = false;
      service.pause();
      service.resume();
      await service.flushEvents();
      await Future<void>.delayed(Duration.zero);

      expect(store.session?.refreshToken, 'rotated-2');
      expect(store.session?.serverUrl, 'http://127.0.0.1:8080');
      expect(service.credentialsUnsaved, isFalse);
      expect(reports, [true, false]);
    });

    test('overlapping resumes share one retry while storage fails', () async {
      store.failWrites = true;
      await rotate(sampleSession(refreshToken: 'rotated-1'));
      expect(store.failedWrites, sequence);

      reopen(times: 3);
      await service.flushEvents();
      expect(store.failedWrites, 2 * sequence);
      expect(service.credentialsUnsaved, isTrue);

      // A finished retry does not block the next one.
      reopen(times: 2);
      await service.flushEvents();
      expect(store.failedWrites, 3 * sequence);
    });

    test('overlapping resumes write once when storage recovers', () async {
      store.failWrites = true;
      await rotate(sampleSession(refreshToken: 'rotated-1'));

      final gate = delayGate = Completer<void>();
      reopen();
      await Future<void>.delayed(Duration.zero);
      expect(store.failedWrites, sequence + 1);
      reopen(times: 2);
      store.failWrites = false;
      gate.complete();
      await service.flushEvents();
      await Future<void>.delayed(Duration.zero);

      expect(store.failedWrites, sequence + 1);
      expect(store.writeCalls, 1);
      expect(store.session?.refreshToken, 'rotated-1');
      expect(reports, [true, false]);
    });

    test('a newer rotation gets its own retry on resume', () async {
      store.failWrites = true;
      await rotate(sampleSession(refreshToken: 'rotated-1'));

      final gate = delayGate = Completer<void>();
      reopen();
      await Future<void>.delayed(Duration.zero);
      expect(store.failedWrites, sequence + 1);
      // The retry of the first session is running; the second one arrives.
      bridge.emit(
        EngineSessionEvent.rotated(sampleSession(refreshToken: 'rotated-2')),
      );
      await Future<void>.delayed(Duration.zero);
      reopen(times: 2);
      gate.complete();
      await service.flushEvents();

      // The old retry stops; the rotation writes, then one retry follows.
      expect(store.failedWrites, sequence + 1 + 2 * sequence);
      expect(service.credentialsUnsaved, isTrue);

      store.failWrites = false;
      reopen(times: 2);
      await service.flushEvents();
      expect(store.writeCalls, 1);
      expect(store.session?.refreshToken, 'rotated-2');
      expect(service.credentialsUnsaved, isFalse);
    });

    test('the next rotation clears the warning when its write works', () async {
      store.failWrites = true;
      await rotate(sampleSession(refreshToken: 'rotated-1'));

      store.failWrites = false;
      await rotate(sampleSession(refreshToken: 'rotated-2'));

      expect(store.session?.refreshToken, 'rotated-2');
      expect(service.credentialsUnsaved, isFalse);
    });

    test('reports both warnings when exhausted writes and cleanup delete fail, then clears both on retry (4957842662)', () async {
      final notClearedReports = <bool>[];
      final notClearedSub = service.credentialsNotClearedStream.listen(
        notClearedReports.add,
      );
      addTearDown(notClearedSub.cancel);

      store
        ..failWrites = true
        ..failClears = true;

      await rotate(sampleSession(refreshToken: 'newest-1'));

      expect(store.failedWrites, EngineService.persistRetryDelays.length + 1);
      expect(store.clearAttempts, 1);
      expect(store.session?.refreshToken, 'stored-refresh');
      expect(service.credentialsUnsaved, isTrue);
      expect(service.credentialsNotCleared, isTrue);
      expect(reports, [true]);
      expect(notClearedReports, [true]);

      store
        ..failWrites = false
        ..failClears = false;
      await service.retryUnsavedCredentials();
      await Future<void>.delayed(Duration.zero);

      expect(store.session?.refreshToken, 'newest-1');
      expect(service.credentialsUnsaved, isFalse);
      expect(service.credentialsNotCleared, isFalse);
      expect(reports, [true, false]);
      expect(notClearedReports, [true, false]);
    });

    test('newer rotation arriving during exhausted-write cleanup prevents obsolete result from setting or clearing warnings (4957842662)', () async {
      final clearGate = Completer<void>();
      final writeGate = Completer<void>();
      addTearDown(() {
        if (!clearGate.isCompleted) clearGate.complete();
        if (!writeGate.isCompleted) writeGate.complete();
      });
      store
        ..failWrites = true
        ..failClears = true
        ..clearGate = clearGate;

      bridge.emit(
        EngineSessionEvent.rotated(sampleSession(refreshToken: 'rotated-1')),
      );
      while (store.clearAttempts == 0) {
        await Future<void>.delayed(Duration.zero);
      }

      // A newer rotation arrives while the obsolete cleanup is still running.
      store
        ..failWrites = false
        ..failClears = false
        ..writeSessionGate = writeGate;
      bridge.emit(
        EngineSessionEvent.rotated(sampleSession(refreshToken: 'rotated-2')),
      );
      await Future<void>.delayed(Duration.zero);

      // The obsolete cleanup fails, but must not set either warning for the
      // newer rotation.
      clearGate.completeError(StateError('obsolete cleanup failed'));
      await Future<void>.delayed(Duration.zero);

      expect(service.credentialsNotCleared, isFalse);
      expect(service.credentialsUnsaved, isFalse);

      writeGate.complete();
      await service.flushEvents();
      await Future<void>.delayed(Duration.zero);

      expect(store.session?.refreshToken, 'rotated-2');
      expect(service.credentialsUnsaved, isFalse);
      expect(service.credentialsNotCleared, isFalse);
    });

    test('obsolete succeeding cleanup during a newer rotation cannot clear active warnings (4957842662)', () async {
      // Seed both warnings as true from a prior exhausted write + failed clear.
      store
        ..failWrites = true
        ..failClears = true;
      await rotate(sampleSession(refreshToken: 'rotated-1'));
      expect(service.credentialsUnsaved, isTrue);
      expect(service.credentialsNotCleared, isTrue);

      // Next rotation fails writes and enters cleanup; allow cleanup to succeed
      // only after a third rotation has already arrived.
      final clearGate = Completer<void>();
      final writeGate = Completer<void>();
      addTearDown(() {
        if (!clearGate.isCompleted) clearGate.complete();
        if (!writeGate.isCompleted) writeGate.complete();
      });
      store
        ..failWrites = true
        ..failClears = false
        ..clearGate = clearGate;
      final clearsBefore = store.clearAttempts;
      bridge.emit(
        EngineSessionEvent.rotated(sampleSession(refreshToken: 'rotated-2')),
      );
      while (store.clearAttempts == clearsBefore) {
        await Future<void>.delayed(Duration.zero);
      }

      store
        ..failWrites = false
        ..writeSessionGate = writeGate;
      bridge.emit(
        EngineSessionEvent.rotated(sampleSession(refreshToken: 'rotated-3')),
      );
      await Future<void>.delayed(Duration.zero);

      clearGate.complete();
      await Future<void>.delayed(Duration.zero);

      // The obsolete cleanup succeeded, but a newer event is active so it
      // must not clear warnings before the newer write finishes.
      expect(service.credentialsNotCleared, isTrue);
      expect(service.credentialsUnsaved, isTrue);

      writeGate.complete();
      await service.flushEvents();
      await Future<void>.delayed(Duration.zero);

      expect(store.session?.refreshToken, 'rotated-3');
      expect(service.credentialsUnsaved, isFalse);
      expect(service.credentialsNotCleared, isFalse);
    });
  });

  group(
    'persistAuthSession shares persistence and failure reporting (4957842739)',
    () {
      test('retries, cleans up stale token, retains newest session, and recovers on retry', () async {
        final bridge = FakeEngineBridge();
        final store = FailingSessionStore()
          ..serverUrl = 'http://127.0.0.1:8080'
          ..session = sampleSession(refreshToken: 'stale-token');
        final waits = <Duration>[];
        final service = EngineService(
          bridge: bridge,
          sessionStore: store,
          platform: 'android',
          retryDelay: (delay) async => waits.add(delay),
        );
        addTearDown(service.dispose);
        await service.ensureStarted();

        store.failWrites = true;
        final newest = sampleSession(refreshToken: 'auth-newest');
        late SessionIdentity identity;
        await service.coordinateSession(() async {
          identity = await service.persistAuthSession(
            newest,
            afterRevision: service.sessionRevision,
          );
        });

        expect(identity, newest.identity);
        expect(store.failedWrites, EngineService.persistRetryDelays.length + 1);
        expect(waits, EngineService.persistRetryDelays);
        expect(store.clearAttempts, 1);
        expect(store.session, isNull);
        expect(service.credentialsUnsaved, isTrue);
        expect(service.credentialsNotCleared, isFalse);

        store.failWrites = false;
        await service.retryUnsavedCredentials();

        expect(store.session, newest);
        expect(service.credentialsUnsaved, isFalse);
        expect(service.credentialsNotCleared, isFalse);
      });

      test(
        'adopts a newer rotation arriving during a failing auth write',
        () async {
          final bridge = FakeEngineBridge();
          final store = FailingSessionStore()
            ..serverUrl = 'http://127.0.0.1:8080';
          late EngineService service;
          final replacement = sampleSession(
            refreshToken: 'rotated-during-write',
          );
          var emitted = false;
          service = EngineService(
            bridge: bridge,
            sessionStore: store,
            platform: 'android',
            retryDelay: (_) async {
              if (!emitted) {
                emitted = true;
                store.failWrites = false;
                bridge.emit(EngineSessionEvent.rotated(replacement));
                await Future<void>.delayed(Duration.zero);
              }
            },
          );
          addTearDown(service.dispose);
          await service.ensureStarted();

          store.failWrites = true;
          final authSession = sampleSession(refreshToken: 'auth-initial');
          late SessionIdentity identity;
          await service.coordinateSession(() async {
            identity = await service.persistAuthSession(
              authSession,
              afterRevision: service.sessionRevision,
            );
          });
          await service.flushEvents();

          expect(identity, replacement.identity);
          expect(store.session, replacement);
          expect(service.credentialsUnsaved, isFalse);
          expect(service.credentialsNotCleared, isFalse);
        },
      );

      test(
        'rejects an auth write when sign-out arrives during retry',
        () async {
          final bridge = FakeEngineBridge();
          final store = FailingSessionStore()
            ..serverUrl = 'http://127.0.0.1:8080'
            ..session = sampleSession(refreshToken: 'stale-token');
          var emitted = false;
          final service = EngineService(
            bridge: bridge,
            sessionStore: store,
            platform: 'android',
            retryDelay: (_) async {
              if (!emitted) {
                emitted = true;
                bridge.emit(const EngineSessionEvent.signedOut());
                await Future<void>.delayed(Duration.zero);
              }
            },
          );
          addTearDown(service.dispose);
          await service.ensureStarted();

          store.failWrites = true;
          await expectLater(
            service.coordinateSession(
              () => service.persistAuthSession(
                sampleSession(refreshToken: 'auth-initial'),
                afterRevision: service.sessionRevision,
              ),
            ),
            throwsA(
              isA<RelayFailure>().having(
                (f) => f.code,
                'code',
                RelayErrorCode.unauthorized,
              ),
            ),
          );
          await service.flushEvents();

          expect(store.session, isNull);
          expect(service.credentialsUnsaved, isFalse);
          expect(service.credentialsNotCleared, isFalse);
        },
      );
    },
  );

  group('sign-outs after the initial state (CE-043)', () {
    late FakeEngineBridge bridge;
    late _FailingClearStore store;
    late EngineService service;
    late List<Duration> waits;
    late List<bool> notCleared;
    late int signOuts;
    final stored = sampleSession(refreshToken: 'stored-refresh');

    setUp(() async {
      bridge = FakeEngineBridge();
      store = _FailingClearStore()
        ..serverUrl = 'http://127.0.0.1:8080'
        ..session = stored;
      waits = [];
      notCleared = [];
      signOuts = 0;
      service = EngineService(
        bridge: bridge,
        sessionStore: store,
        platform: 'android',
        retryDelay: (delay) async => waits.add(delay),
      );
      addTearDown(service.dispose);
      final out = service.signedOutStream.listen((_) => signOuts += 1);
      addTearDown(out.cancel);
      final reports = service.credentialsNotClearedStream.listen(
        notCleared.add,
      );
      addTearDown(reports.cancel);
      await service.ensureStarted();
    });

    test('a later sign-out ends a session the engine kept offline', () async {
      // The engine's stream starts with its current state: signed out.
      await service.flushEvents();
      expect(store.session, stored);
      expect(signOuts, 0);
      // A transient restore failure kept the credential; no rotation fires.
      expect(
        service.registerRetainedSession(signOutsSeen: service.signOutCount),
        isTrue,
      );
      expect(service.hasRetainedSession, isTrue);

      // Back online, the refresh is rejected (or the socket closes with
      // 4002), and the engine signs out.
      await _deliver(bridge, service, const EngineSessionEvent.signedOut());

      expect(store.session, isNull);
      expect(signOuts, 1);
      expect(service.signOutCount, 1);
      expect(service.hasRetainedSession, isFalse);
    });

    test('a session signed out before it was registered is refused', () async {
      await service.flushEvents();
      final seen = service.signOutCount;

      await _deliver(bridge, service, const EngineSessionEvent.signedOut());

      expect(service.registerRetainedSession(signOutsSeen: seen), isFalse);
      expect(service.hasRetainedSession, isFalse);
      expect(store.session, isNull);
    });

    test('a sign-out reaches the app when storage will not delete', () async {
      await _deliver(
        bridge,
        service,
        EngineSessionEvent.rotated(sampleSession(refreshToken: 'active')),
      );
      expect(store.session?.refreshToken, 'active');
      store.failClears = true;

      await _deliver(bridge, service, const EngineSessionEvent.signedOut());

      expect(signOuts, 1);
      expect(store.clearAttempts, EngineService.persistRetryDelays.length + 1);
      expect(waits, EngineService.persistRetryDelays);
      expect(store.session?.refreshToken, 'active');
      expect(service.credentialsNotCleared, isTrue);
      expect(notCleared, [true]);

      // The next session written replaces the stale copy.
      store.failClears = false;
      await _deliver(
        bridge,
        service,
        EngineSessionEvent.rotated(sampleSession(refreshToken: 'next')),
      );
      expect(store.session?.refreshToken, 'next');
      expect(service.credentialsNotCleared, isFalse);
      expect(notCleared, [true, false]);
    });

    test('a failed delete is not retried over a newer session', () async {
      final retrying = EngineService(
        bridge: bridge,
        sessionStore: store,
        platform: 'android',
        retryDelay: (delay) async {
          waits.add(delay);
          // A new login lands while the delete waits to be retried.
          store.failClears = false;
          bridge.emit(
            EngineSessionEvent.rotated(sampleSession(refreshToken: 'login')),
          );
          await Future<void>.delayed(Duration.zero);
        },
      );
      addTearDown(retrying.dispose);
      await service.dispose();
      await retrying.ensureStarted();
      await _deliver(
        bridge,
        retrying,
        EngineSessionEvent.rotated(sampleSession(refreshToken: 'active')),
      );
      store.failClears = true;

      await _deliver(bridge, retrying, const EngineSessionEvent.signedOut());
      await retrying.flushEvents();

      expect(store.clearAttempts, 1);
      expect(store.session?.refreshToken, 'login');
      expect(retrying.credentialsNotCleared, isFalse);
    });
  });

  group('ending the local session when the server is unreachable (F4)', () {
    test('restarts the engine and ignores queued rotations', () async {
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
      bridge.emit(EngineSessionEvent.rotated(sampleSession()));
      await Future<void>.delayed(Duration.zero);
      // A second rotation waits behind the first, still-running write.
      bridge.emit(
        EngineSessionEvent.rotated(sampleSession(refreshToken: 'late')),
      );
      await Future<void>.delayed(Duration.zero);

      final ending = service.endLocalSession();
      await Future<void>.delayed(Duration.zero);
      gate.complete();
      await ending;
      await store.clearSession();
      await service.flushEvents();

      expect(store.session, isNull);
      expect(bridge.calls.skip(3), [
        'shutdown',
        'start:http://127.0.0.1:8080',
        'sessionStream',
      ]);
      expect(service.currentServerUrl, 'http://127.0.0.1:8080');
    });
  });

  group('non-blocking shutdown (points 6, 7, 8)', () {
    testWidgets('event loop timer fires while shutdown is held open', (
      tester,
    ) async {
      final bridge = FakeEngineBridge();
      final service = EngineService(
        bridge: bridge,
        sessionStore: FakeSessionStore()..serverUrl = 'http://first',
        platform: 'android',
      );
      addTearDown(service.dispose);

      var started = false;
      unawaited(service.ensureStarted().then((_) => started = true));
      await tester.pump();
      expect(started, isTrue);

      final gate = bridge.shutdownGate = Completer<void>();
      var switched = false;
      unawaited(
        service.ensureStarted('http://second').then((_) => switched = true),
      );
      await tester.pump();
      expect(bridge.calls, contains('shutdown'));

      var timerFired = false;
      Timer(const Duration(milliseconds: 25), () => timerFired = true);
      await tester.pump(const Duration(milliseconds: 25));
      expect(timerFired, isTrue);
      expect(switched, isFalse);

      bridge.shutdownGate = null;
      gate.complete();
      await tester.pump();
      expect(switched, isTrue);
      expect(service.currentServerUrl, 'http://second');
    });

    test('incomplete stop on server change never starts, resets queue, and keeps credentials', () async {
      final bridge = FakeEngineBridge();
      final stored = sampleSession(refreshToken: 'keep-me');
      final store = FakeSessionStore()
        ..serverUrl = 'http://first'
        ..session = stored;
      final service = EngineService(
        bridge: bridge,
        sessionStore: store,
        platform: 'android',
      );
      addTearDown(service.dispose);
      await service.ensureStarted();

      final gate = bridge.shutdownGate = Completer<void>();
      final entered = bridge.shutdownEntered = Completer<void>();
      bridge.stayRunningOnShutdownFailure = true;
      bridge.shutdownFailure = const RelayFailure(RelayErrorCode.internal);

      final switchFuture = service.ensureStarted('http://second');
      await entered.future;
      gate.complete();

      await expectLater(
        switchFuture,
        throwsA(
          isA<RelayFailure>().having(
            (f) => f.code,
            'code',
            RelayErrorCode.internal,
          ),
        ),
      );
      expect(bridge.startedUrls, ['http://first']);
      expect(store.session, stored);
      expect(store.serverUrl, 'http://first');
      expect(service.currentServerUrl, isNull);

      // Once the engine finishes stopping, the queue is free and retry works.
      bridge.shutdownGate = null;
      bridge.shutdownFailure = null;
      bridge.completePendingShutdown();
      await service.ensureStarted('http://second');
      expect(service.currentServerUrl, 'http://second');

      // `_restarting` was reset: rotations on the new engine are handled.
      final rotated = sampleSession(
        refreshToken: 'after-retry',
        serverUrl: 'http://second',
      );
      await _deliver(bridge, service, EngineSessionEvent.rotated(rotated));
      expect(store.session?.refreshToken, 'after-retry');
    });

    testWidgets(
      'incomplete stop after failed readiness throws original error and preserves credentials',
      (tester) async {
        final silent = Completer<void>();
        final bridge = FakeEngineBridge()
          ..initialReadGate = silent
          ..stayRunningOnShutdownFailure = true
          ..shutdownFailure = const RelayFailure(RelayErrorCode.internal);
        final stored = sampleSession(refreshToken: 'keep-me');
        final store = FakeSessionStore()
          ..serverUrl = 'http://first'
          ..session = stored;
        final service = EngineService(
          bridge: bridge,
          sessionStore: store,
          platform: 'android',
          readinessTimeout: const Duration(seconds: 1),
        );
        addTearDown(service.dispose);

        Object? startError;
        unawaited(
          service.ensureStarted().then(
            (_) {},
            onError: (Object error) => startError = error,
          ),
        );
        await tester.pump();
        await tester.pump(const Duration(seconds: 1));
        await tester.pump();

        expect(startError, isA<TimeoutException>());
        expect(bridge.startedUrls, ['http://first']);
        expect(store.session, stored);
        expect(service.currentServerUrl, isNull);

        // Queue is free and `_restarting` was reset for the next start.
        bridge.initialReadGate = null;
        bridge.shutdownFailure = null;
        bridge.completePendingShutdown();
        var restarted = false;
        unawaited(service.ensureStarted().then((_) => restarted = true));
        silent.complete();
        await tester.pump();
        expect(restarted, isTrue);
        expect(service.currentServerUrl, 'http://first');

        final rotated = sampleSession(refreshToken: 'new-token');
        bridge.emit(EngineSessionEvent.rotated(rotated));
        await tester.pump();
        await service.flushEvents();
        await tester.pump();
        expect(store.session?.refreshToken, 'new-token');
      },
    );

    test(
      'incomplete stop in endLocalSession never restarts and frees queue',
      () async {
        final bridge = FakeEngineBridge()
          ..stayRunningOnShutdownFailure = true
          ..shutdownFailure = const RelayFailure(RelayErrorCode.internal);
        final store = FakeSessionStore()..serverUrl = 'http://first';
        final service = EngineService(
          bridge: bridge,
          sessionStore: store,
          platform: 'android',
        );
        addTearDown(service.dispose);
        await service.ensureStarted();

        await expectLater(
          service.endLocalSession(),
          throwsA(
            isA<RelayFailure>().having(
              (f) => f.code,
              'code',
              RelayErrorCode.internal,
            ),
          ),
        );
        expect(bridge.startedUrls, ['http://first']);
        expect(service.currentServerUrl, isNull);

        bridge.shutdownFailure = null;
        bridge.completePendingShutdown();
        await service.ensureStarted('http://first');
        expect(service.currentServerUrl, 'http://first');
        expect(bridge.startedUrls, ['http://first', 'http://first']);
      },
    );

    test('hot restart during running shutdown waits, fails if still running, and succeeds on retry', () async {
      final bridge = FakeEngineBridge()
        ..state = FakeEngineState.running
        ..currentShutdownStatus = EngineShutdownStatus.running;
      final waitGate = bridge.waitForShutdownGate = Completer<void>();
      var waitEntered = bridge.waitForShutdownEntered = Completer<void>();
      final store = FakeSessionStore()..serverUrl = 'http://127.0.0.1:8080';

      // Fresh EngineService (as after hot restart) sees running shutdown and
      // throws the plain internal error if it is still running after limit.
      final firstAfterRestart = EngineService(
        bridge: bridge,
        sessionStore: store,
        platform: 'android',
      );
      addTearDown(firstAfterRestart.dispose);
      final attempt = firstAfterRestart.ensureStarted();
      await waitEntered.future;
      waitGate.complete();
      await expectLater(
        attempt,
        throwsA(
          isA<RelayFailure>().having(
            (f) => f.code,
            'code',
            RelayErrorCode.internal,
          ),
        ),
      );
      expect(bridge.startedUrls, isEmpty);

      // Second try while running waits and starts as soon as engine finishes.
      final secondGate = bridge.waitForShutdownGate = Completer<void>();
      waitEntered = bridge.waitForShutdownEntered = Completer<void>();
      final retryAttempt = firstAfterRestart.ensureStarted();
      await waitEntered.future;
      expect(bridge.startedUrls, isEmpty);
      bridge.completePendingShutdown();
      expect(secondGate.isCompleted, isTrue);
      await retryAttempt;
      expect(firstAfterRestart.currentServerUrl, 'http://127.0.0.1:8080');
      expect(bridge.startedUrls, ['http://127.0.0.1:8080']);
    });

    test('pause while shutdown is held open pauses the next engine', () async {
      final bridge = FakeEngineBridge();
      final service = EngineService(
        bridge: bridge,
        sessionStore: FakeSessionStore()..serverUrl = 'http://first',
        platform: 'android',
      );
      addTearDown(service.dispose);
      await service.ensureStarted();

      final gate = bridge.shutdownGate = Completer<void>();
      final entered = bridge.shutdownEntered = Completer<void>();
      final switching = service.ensureStarted('http://second');
      await entered.future;

      service.pause();
      expect(bridge.refusedCalls, isEmpty);

      bridge.shutdownGate = null;
      gate.complete();
      await switching;
      expect(bridge.state, FakeEngineState.paused);
      expect(bridge.startedUrls, ['http://first', 'http://second']);
    });

    test(
      'resume while shutdown is held open leaves the next engine running',
      () async {
        final bridge = FakeEngineBridge();
        final service = EngineService(
          bridge: bridge,
          sessionStore: FakeSessionStore()..serverUrl = 'http://first',
          platform: 'android',
        );
        addTearDown(service.dispose);
        await service.ensureStarted();
        service.pause();

        final gate = bridge.shutdownGate = Completer<void>();
        final entered = bridge.shutdownEntered = Completer<void>();
        final switching = service.ensureStarted('http://second');
        await entered.future;

        service.resume();
        expect(bridge.refusedCalls, isEmpty);

        bridge.shutdownGate = null;
        gate.complete();
        await switching;
        expect(bridge.state, FakeEngineState.running);
      },
    );

    test('rotated session while shutdown is held open is discarded', () async {
      final bridge = FakeEngineBridge();
      final store = _GatedSessionStore()..serverUrl = 'http://first';
      final service = EngineService(
        bridge: bridge,
        sessionStore: store,
        platform: 'android',
      );
      addTearDown(service.dispose);
      await service.ensureStarted();

      final writeGate = store.gate = Completer<void>();
      final writeEntered = store.writeEntered = Completer<void>();
      final first = sampleSession(refreshToken: 'first-refresh');
      final stale = sampleSession(refreshToken: 'stale-refresh');
      bridge.emit(EngineSessionEvent.rotated(first));
      await writeEntered.future;
      bridge.emit(EngineSessionEvent.rotated(stale));
      await pumpEventQueue();

      final shutdownGate = bridge.shutdownGate = Completer<void>();
      final shutdownEntered = bridge.shutdownEntered = Completer<void>();
      final ending = service.endLocalSession();
      await shutdownEntered.future;

      bridge.emit(
        EngineSessionEvent.rotated(
          sampleSession(refreshToken: 'during-shutdown'),
        ),
      );
      writeGate.complete();
      await service.flushEvents();
      expect(store.session?.refreshToken, 'first-refresh');

      bridge.shutdownGate = null;
      shutdownGate.complete();
      await ending;
      expect(store.session?.refreshToken, 'first-refresh');
    });

    test(
      'second sign-out while shutdown is held open queues behind first',
      () async {
        final bridge = FakeEngineBridge();
        final service = EngineService(
          bridge: bridge,
          sessionStore: FakeSessionStore()..serverUrl = 'http://first',
          platform: 'android',
        );
        addTearDown(service.dispose);
        await service.ensureStarted();

        final gate = bridge.shutdownGate = Completer<void>();
        final entered = bridge.shutdownEntered = Completer<void>();
        final firstStop = service.endLocalSession();
        await entered.future;
        final secondStop = service.endLocalSession();
        await pumpEventQueue();

        expect(bridge.calls.where((c) => c == 'shutdown'), hasLength(1));

        bridge.shutdownGate = null;
        gate.complete();
        await Future.wait([firstStop, secondStop]);
        expect(bridge.calls.where((c) => c == 'shutdown'), hasLength(2));
        expect(service.currentServerUrl, 'http://first');
      },
    );

    test(
      'server change while shutdown is held open queues behind stop',
      () async {
        final bridge = FakeEngineBridge();
        final service = EngineService(
          bridge: bridge,
          sessionStore: FakeSessionStore()..serverUrl = 'http://first',
          platform: 'android',
        );
        addTearDown(service.dispose);
        await service.ensureStarted();

        final gate = bridge.shutdownGate = Completer<void>();
        final entered = bridge.shutdownEntered = Completer<void>();
        final firstSwitch = service.ensureStarted('http://second');
        await entered.future;
        final secondSwitch = service.ensureStarted('http://third');
        await pumpEventQueue();

        expect(bridge.calls.where((c) => c == 'shutdown'), hasLength(1));
        expect(bridge.startedUrls, ['http://first']);

        bridge.shutdownGate = null;
        gate.complete();
        await Future.wait([firstSwitch, secondSwitch]);
        expect(service.currentServerUrl, 'http://third');
        expect(bridge.startedUrls, [
          'http://first',
          'http://second',
          'http://third',
        ]);
      },
    );

    test('begin fails during sign-out: next ensureStarted does not attach or store credentials until begin works', () async {
      final bridge = FakeEngineBridge();
      final store = FakeSessionStore()..serverUrl = 'http://127.0.0.1:8080';
      final service = EngineService(
        bridge: bridge,
        sessionStore: store,
        platform: 'android',
      );
      addTearDown(service.dispose);
      await service.ensureStarted();
      final oldSession = sampleSession(refreshToken: 'old-refresh');
      await _deliver(bridge, service, EngineSessionEvent.rotated(oldSession));
      expect(store.session, oldSession);

      // Simulate clearing storage on sign-out while begin_shutdown fails.
      await store.clearSession();
      bridge.failBeginShutdown = true;
      await expectLater(
        service.endLocalSession(),
        throwsA(
          isA<RelayFailure>().having(
            (f) => f.code,
            'code',
            RelayErrorCode.internal,
          ),
        ),
      );
      expect(bridge.state, FakeEngineState.running);
      expect(bridge.currentShutdownStatus, EngineShutdownStatus.none);

      // While begin_shutdown keeps failing, ensureStarted neither attaches
      // nor replays/stores the old session.
      await expectLater(
        service.ensureStarted(),
        throwsA(
          isA<RelayFailure>().having(
            (f) => f.code,
            'code',
            RelayErrorCode.internal,
          ),
        ),
      );
      expect(bridge.calls.where((c) => c == 'sessionStream'), hasLength(1));
      expect(bridge.startedUrls, ['http://127.0.0.1:8080']);
      expect(store.session, isNull);

      // Once begin_shutdown succeeds, the old engine stops and the next
      // start comes up fresh and signed out.
      bridge.failBeginShutdown = false;
      await service.ensureStarted();
      await pumpEventQueue();
      await service.flushEvents();
      expect(service.currentServerUrl, 'http://127.0.0.1:8080');
      expect(bridge.startedUrls, [
        'http://127.0.0.1:8080',
        'http://127.0.0.1:8080',
      ]);
      expect(bridge.calls.where((c) => c == 'sessionStream'), hasLength(2));
      expect(store.session, isNull);
    });

    test('begin fails during server change: next ensureStarted does not attach or store credentials until begin works', () async {
      final bridge = FakeEngineBridge();
      final store = FakeSessionStore()..serverUrl = 'http://first';
      final service = EngineService(
        bridge: bridge,
        sessionStore: store,
        platform: 'android',
      );
      addTearDown(service.dispose);
      await service.ensureStarted();
      final oldSession = sampleSession(
        refreshToken: 'first-refresh',
        serverUrl: 'http://first',
      );
      await _deliver(bridge, service, EngineSessionEvent.rotated(oldSession));
      await store.clearSession();

      bridge.failBeginShutdown = true;
      await expectLater(
        service.ensureStarted('http://second'),
        throwsA(
          isA<RelayFailure>().having(
            (f) => f.code,
            'code',
            RelayErrorCode.internal,
          ),
        ),
      );
      expect(bridge.startedUrls, ['http://first']);
      expect(store.serverUrl, 'http://first');
      expect(store.session, isNull);
      expect(bridge.calls.where((c) => c == 'sessionStream'), hasLength(1));

      await expectLater(
        service.ensureStarted('http://second'),
        throwsA(
          isA<RelayFailure>().having(
            (f) => f.code,
            'code',
            RelayErrorCode.internal,
          ),
        ),
      );
      expect(bridge.startedUrls, ['http://first']);
      expect(store.serverUrl, 'http://first');
      expect(store.session, isNull);
      expect(bridge.calls.where((c) => c == 'sessionStream'), hasLength(1));

      bridge.failBeginShutdown = false;
      await service.ensureStarted('http://second');
      await pumpEventQueue();
      await service.flushEvents();
      expect(service.currentServerUrl, 'http://second');
      expect(store.serverUrl, 'http://second');
      expect(bridge.startedUrls, ['http://first', 'http://second']);
      expect(store.session, isNull);
    });

    test('cancellation error during held server-change shutdown is observed and still surfaces on clean stop', () async {
      final bridge = FakeEngineBridge();
      final service = EngineService(
        bridge: bridge,
        sessionStore: FakeSessionStore()..serverUrl = 'http://first',
        platform: 'android',
      );
      addTearDown(service.dispose);
      await service.ensureStarted();

      final shutdownGate = bridge.shutdownGate = Completer<void>();
      final shutdownEntered = bridge.shutdownEntered = Completer<void>();
      final cancelGate = Completer<void>();
      bridge.onSessionCancel = () => cancelGate.future;

      final switching = service.ensureStarted('http://second');
      await shutdownEntered.future;
      cancelGate.completeError(StateError('cancel boom'));
      // Yield while shutdown stays held: no unhandled async error occurs.
      await pumpEventQueue();

      bridge.shutdownGate = null;
      shutdownGate.complete();
      await expectLater(switching, throwsStateError);
    });

    test('cancellation error during held endLocalSession shutdown is observed without unhandled error', () async {
      final bridge = FakeEngineBridge();
      final service = EngineService(
        bridge: bridge,
        sessionStore: FakeSessionStore()..serverUrl = 'http://first',
        platform: 'android',
      );
      addTearDown(service.dispose);
      await service.ensureStarted();

      final shutdownGate = bridge.shutdownGate = Completer<void>();
      final shutdownEntered = bridge.shutdownEntered = Completer<void>();
      final cancelGate = Completer<void>();
      bridge.onSessionCancel = () => cancelGate.future;
      bridge.shutdownFailure = const RelayFailure(RelayErrorCode.internal);

      final ending = service.endLocalSession();
      await shutdownEntered.future;
      cancelGate.completeError(StateError('cancel boom'));
      await pumpEventQueue();

      bridge.shutdownGate = null;
      shutdownGate.complete();
      await expectLater(
        ending,
        throwsA(
          isA<RelayFailure>().having(
            (f) => f.code,
            'code',
            RelayErrorCode.internal,
          ),
        ),
      );
    });

    testWidgets(
      'cancellation error during held failed-readiness shutdown is observed and throws original readiness error',
      (tester) async {
        final silent = Completer<void>();
        final shutdownGate = Completer<void>();
        final shutdownEntered = Completer<void>();
        final cancelGate = Completer<void>();
        final bridge = FakeEngineBridge()
          ..initialReadGate = silent
          ..shutdownGate = shutdownGate
          ..shutdownEntered = shutdownEntered
          ..onSessionCancel = () => cancelGate.future;
        final service = EngineService(
          bridge: bridge,
          sessionStore: FakeSessionStore()..serverUrl = 'http://first',
          platform: 'android',
          readinessTimeout: const Duration(seconds: 1),
        );
        addTearDown(service.dispose);

        Object? startError;
        unawaited(
          service.ensureStarted().then(
            (_) {},
            onError: (Object error) => startError = error,
          ),
        );
        await tester.pump();
        await tester.pump(const Duration(seconds: 1));
        await shutdownEntered.future;

        cancelGate.completeError(StateError('cancel boom'));
        await tester.pump();
        expect(startError, isNull);

        bridge.shutdownGate = null;
        shutdownGate.complete();
        await tester.pump();
        expect(startError, isA<TimeoutException>());
        silent.complete();
      },
    );
  });
}
