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
  Completer<void>? initialReadGate;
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
    startedUrls.add(serverUrl);
    startedPlatforms.add(platform);
    startedDeviceNames.add(deviceName);
    _currentState = const EngineSessionEvent.signedOut();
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
    _readingState = false;
    _streamController = StreamController<EngineSessionEvent>.broadcast(
      onCancel: () => sessionCancellations += 1,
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
    final controller = StreamController<EngineSessionEvent>(
      onCancel: () => stopped!.future,
    );
    controller.add(const EngineSessionEvent.signedOut());
    return controller.stream;
  }

  @override
  void shutdown() {
    stopped!.complete();
    super.shutdown();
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

  group('a rotated session secure storage refuses is not swallowed (F8)', () {
    late FakeEngineBridge bridge;
    late FailingSessionStore store;
    late EngineService service;
    late List<Duration> waits;
    late List<bool> reports;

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
      service = EngineService(
        bridge: bridge,
        sessionStore: store,
        platform: 'android',
        retryDelay: (delay) async => waits.add(delay),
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
}
