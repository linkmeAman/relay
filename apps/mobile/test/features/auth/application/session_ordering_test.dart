import 'dart:async';

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:relay/core/errors/relay_failure.dart';
import 'package:relay/features/auth/application/session_controller.dart';
import 'package:relay/features/auth/application/session_state.dart';
import 'package:relay/features/auth/data/auth_repository.dart';
import 'package:relay/services/engine/engine_service.dart';
import 'package:relay/services/secure_storage/session_store.dart';

import '../../../services/engine/engine_service_test.dart';
import '../../../support/fakes.dart';

class _NativeSessionAuth extends FakeAuthRepository {
  _NativeSessionAuth(this.bridge);

  final FakeEngineBridge bridge;
  Future<void> Function()? beforeLoginReturns;
  Future<void> Function()? beforeRestoreReturns;
  String? validRefreshToken;
  bool emitLoginRotation = true;
  bool emitRestoreRotation = true;

  @override
  Future<StoredSession> login({
    required String serverUrl,
    required String handle,
    required String password,
    required String platform,
    String? deviceName,
  }) async {
    final session = await super.login(
      serverUrl: serverUrl,
      handle: handle,
      password: password,
      platform: platform,
      deviceName: deviceName,
    );
    engineIdentity = session.identity;
    if (emitLoginRotation) bridge.emit(EngineSessionEvent.rotated(session));
    await beforeLoginReturns?.call();
    return session;
  }

  @override
  Future<StoredSession> restore({
    required String serverUrl,
    required StoredSession session,
    required bool Function() isCurrent,
  }) async {
    if (validRefreshToken != null &&
        session.refreshToken != validRefreshToken) {
      throw const RelayFailure(RelayErrorCode.unauthorized);
    }
    engineIdentity = session.identity;
    final rotated = await super.restore(
      serverUrl: serverUrl,
      session: session,
      isCurrent: isCurrent,
    );
    if (emitRestoreRotation) bridge.emit(EngineSessionEvent.rotated(rotated));
    await beforeRestoreReturns?.call();
    return rotated;
  }

  void revoke() {
    engineIdentity = null;
    bridge.emit(const EngineSessionEvent.signedOut());
  }

  @override
  Future<void> logout({
    required String serverUrl,
    required String sessionId,
  }) async {
    revoke();
    await super.logout(serverUrl: serverUrl, sessionId: sessionId);
  }
}

Future<void> _tick() => Future<void>.delayed(Duration.zero);

void main() {
  group('ordered session coordination', () {
    late FakeEngineBridge bridge;
    late FakeSessionStore store;
    late _NativeSessionAuth auth;
    late EngineService engine;
    late ProviderContainer container;
    late SessionController controller;

    setUp(() {
      bridge = FakeEngineBridge();
      store = FakeSessionStore()..serverUrl = 'http://127.0.0.1:8080';
      auth = _NativeSessionAuth(bridge);
      engine = EngineService(
        bridge: bridge,
        sessionStore: store,
        platform: 'android',
      );
      container = ProviderContainer(
        overrides: [
          authRepositoryProvider.overrideWithValue(auth),
          sessionStoreProvider.overrideWithValue(store),
          engineServiceProvider.overrideWithValue(engine),
        ],
      );
      controller = container.read(sessionControllerProvider.notifier);
    });

    tearDown(() async {
      container.dispose();
      await engine.dispose();
    });

    Future<bool> login() => controller.login(
      serverUrl: store.serverUrl!,
      handle: 'alice',
      password: 'password123',
    );

    Future<void> drain() async {
      await _tick();
      await engine.flushEvents();
      await _tick();
    }

    test('delayed native snapshot cannot hide an offline revocation', () async {
      final firstRead = Completer<void>();
      addTearDown(() {
        if (!firstRead.isCompleted) firstRead.complete();
      });
      bridge.initialReadGate = firstRead;
      store.session = sampleSession();
      auth.failures['restore'] = failure(RelayErrorCode.network);

      final starting = engine.ensureStarted();
      final restoring = controller.restore();
      await _tick();
      // Without readiness, restore mutates Rust before its first state read.
      expect(auth.restoreCalls, 0);
      expect(
        container.read(sessionControllerProvider).status,
        isNot(SessionStatus.signedIn),
      );

      firstRead.complete();
      await starting;
      await restoring;
      expect(
        container.read(sessionControllerProvider).status,
        SessionStatus.signedIn,
      );
      expect(store.session, isNotNull);

      auth.revoke();
      await drain();
      expect(
        container.read(sessionControllerProvider).status,
        SessionStatus.signedOut,
      );
      expect(
        container.read(sessionControllerProvider).failure?.code,
        RelayErrorCode.unauthorized,
      );
      expect(store.session, isNull);
    });

    test(
      'delayed native snapshot also holds login before account mutation',
      () async {
        final firstRead = Completer<void>();
        addTearDown(() {
          if (!firstRead.isCompleted) firstRead.complete();
        });
        bridge.initialReadGate = firstRead;
        final signingIn = login();
        await _tick();
        expect(auth.loginCalls, 0);
        firstRead.complete();
        expect(await signingIn, isTrue);
        expect(
          container.read(sessionControllerProvider).status,
          SessionStatus.signedIn,
        );
      },
    );

    test('queued old sign-out cannot strand a successor login', () async {
      await engine.ensureStarted();
      expect(await login(), isTrue);
      await drain();
      final writing = Completer<void>();
      store.writeSessionGate = writing;
      final attempts = store.writeAttempts;
      bridge.emit(
        EngineSessionEvent.rotated(sampleSession(refreshToken: 'old-rotation')),
      );
      await _tick();
      expect(store.writeAttempts, attempts + 1);

      final signingOut = controller.logout();
      await _tick();
      const successor = StoredSession(
        userId: 'user-1',
        deviceId: 'device-1',
        sessionId: 'successor-session',
        refreshToken: 'successor-refresh',
        serverUrl: 'http://127.0.0.1:8080',
      );
      auth.loginResult = successor;
      final signingIn = login();
      await _tick();
      writing.complete();
      await signingOut;
      expect(await signingIn, isTrue);
      await drain();

      expect(store.session, successor);
      final state = container.read(sessionControllerProvider);
      expect(state.status, SessionStatus.signedIn);
      expect(state.identity, successor.identity);

      // Revision filtering must still accept revocation of the successor.
      auth.revoke();
      await drain();
      expect(
        container.read(sessionControllerProvider).status,
        SessionStatus.signedOut,
      );
      expect(store.session, isNull);
    });

    test(
      'current revocation before login completion still signs out',
      () async {
        await engine.ensureStarted();
        auth.beforeLoginReturns = () async {
          auth.revoke();
          await drain();
        };
        expect(await login(), isFalse);
        await drain();

        final state = container.read(sessionControllerProvider);
        expect(state.status, SessionStatus.signedOut);
        expect(state.failure?.code, RelayErrorCode.unauthorized);
        expect(store.session, isNull);
      },
    );

    for (final restoring in [false, true]) {
      test('delayed ${restoring ? 'restore' : 'login'} result keeps rotation B '
          'restorable', () async {
        await engine.ensureStarted();
        final result = Completer<void>();
        final producedA = Completer<void>();
        addTearDown(() {
          if (!result.isCompleted) result.complete();
        });
        Future<void> holdResult() {
          producedA.complete();
          return result.future;
        }

        final a = sampleSession(refreshToken: 'rotation-A');
        final b = sampleSession(refreshToken: 'rotation-B');
        auth.loginResult = a;
        auth.restoreResult = a;
        if (restoring) {
          store.session = sampleSession();
          auth.beforeRestoreReturns = holdResult;
        } else {
          auth.beforeLoginReturns = holdResult;
        }
        final authenticating = restoring ? controller.restore() : login();
        await producedA.future;
        await drain();
        expect(store.session, a);
        bridge.emit(EngineSessionEvent.rotated(b));
        await drain();
        expect(store.session, b);

        result.complete();
        await authenticating;
        await drain();
        expect(store.session, b);
        expect(
          container.read(sessionControllerProvider).status,
          SessionStatus.signedIn,
        );

        // Cold start with a server that accepts only its newest credential.
        auth.beforeLoginReturns = null;
        auth.beforeRestoreReturns = null;
        auth.validRefreshToken = b.refreshToken;
        auth.restoreResult = b;
        container.dispose();
        await engine.dispose();
        engine = EngineService(
          bridge: bridge,
          sessionStore: store,
          platform: 'android',
        );
        container = ProviderContainer(
          overrides: [
            authRepositoryProvider.overrideWithValue(auth),
            sessionStoreProvider.overrideWithValue(store),
            engineServiceProvider.overrideWithValue(engine),
          ],
        );
        controller = container.read(sessionControllerProvider.notifier);
        await controller.restore();
        await drain();
        expect(store.session, b);
        expect(
          container.read(sessionControllerProvider).status,
          SessionStatus.signedIn,
        );
      });
    }

    test('failed superseded rotation cannot save before revocation', () async {
      await engine.ensureStarted();
      expect(await login(), isTrue);
      await drain();
      final write = Completer<void>();
      store.writeSessionGate = write;
      final attempts = store.writeAttempts;
      bridge.emit(
        EngineSessionEvent.rotated(sampleSession(refreshToken: 'rotation-A')),
      );
      await _tick();
      expect(store.writeAttempts, attempts + 1);
      auth.revoke();
      await _tick();
      expect(
        container.read(sessionControllerProvider).status,
        SessionStatus.signedOut,
      );
      final successor = sampleSession(refreshToken: 'rotation-B');
      auth.loginResult = successor;
      final revision = engine.sessionRevision;
      final signingIn = login();
      await _tick();
      expect(engine.sessionRevision, greaterThan(revision));
      write.completeError(StateError('write failed'));
      expect(await signingIn, isTrue);
      await drain();
      expect(store.session, successor);
      final state = container.read(sessionControllerProvider);
      expect(state.status, SessionStatus.signedIn);
      expect(state.credentialsUnsaved, isFalse);
      expect(engine.credentialsUnsaved, isFalse);
    });

    test('a slow successful login write completes before sign-in', () async {
      await engine.ensureStarted();
      final gate = Completer<void>();
      addTearDown(() {
        if (!gate.isCompleted) gate.complete();
      });
      store.writeSessionGate = gate;
      auth.emitLoginRotation = false;
      var completed = false;
      final signingIn = login().then((value) {
        completed = true;
        return value;
      });
      await _tick();
      expect(store.writeAttempts, 1);
      expect(completed, isFalse);
      expect(store.session, isNull);
      expect(container.read(sessionControllerProvider).failure, isNull);
      gate.complete();
      expect(await signingIn, isTrue);
      await drain();
      expect(store.session, auth.loginResult);
      final state = container.read(sessionControllerProvider);
      expect(state.status, SessionStatus.signedIn);
      expect(state.failure, isNull);
      expect(state.credentialsUnsaved, isFalse);
    });

    test('login adopts newer rotation arriving during a failing write and clears warnings once persisted (4957842739)', () async {
      final failingStore = FailingSessionStore()
        ..serverUrl = 'http://127.0.0.1:8080';
      final replacement = sampleSession(refreshToken: 'rotated-during-retry');
      var rotated = false;
      final retryingEngine = EngineService(
        bridge: bridge,
        sessionStore: failingStore,
        platform: 'android',
        retryDelay: (_) async {
          if (!rotated) {
            rotated = true;
            failingStore.failWrites = false;
            bridge.emit(EngineSessionEvent.rotated(replacement));
            await _tick();
          }
        },
      );
      addTearDown(retryingEngine.dispose);
      await retryingEngine.ensureStarted();
      final retryingContainer = ProviderContainer(
        overrides: [
          authRepositoryProvider.overrideWithValue(auth),
          sessionStoreProvider.overrideWithValue(failingStore),
          engineServiceProvider.overrideWithValue(retryingEngine),
        ],
      );
      addTearDown(retryingContainer.dispose);

      failingStore.failWrites = true;
      auth.emitLoginRotation = false;
      final ok = await retryingContainer
          .read(sessionControllerProvider.notifier)
          .login(
            serverUrl: 'http://127.0.0.1:8080',
            handle: 'alice',
            password: 'password123',
          );
      await retryingEngine.flushEvents();
      await _tick();

      expect(ok, isTrue);
      final state = retryingContainer.read(sessionControllerProvider);
      expect(state.status, SessionStatus.signedIn);
      expect(state.identity, replacement.identity);
      expect(state.credentialsUnsaved, isFalse);
      expect(state.credentialsNotCleared, isFalse);
      expect(failingStore.session, replacement);
    });

    test('a closed initial stream fails startup and can be retried', () async {
      final firstRead = Completer<void>();
      addTearDown(() {
        if (!firstRead.isCompleted) firstRead.complete();
      });
      bridge.initialReadGate = firstRead;
      final starting = engine.ensureStarted();
      await _tick();
      bridge.shutdown();
      var failed = false;
      try {
        await starting;
      } on RelayFailure catch (error) {
        failed = error.code == RelayErrorCode.internal;
      }
      expect(failed, isTrue);
      expect(engine.currentServerUrl, isNull);

      bridge.initialReadGate = null;
      await engine.ensureStarted();
      expect(await login(), isTrue);
    });
  });

  testWidgets('a slow restore write is not timed out', (tester) async {
    final bridge = FakeEngineBridge();
    final store = FakeSessionStore()
      ..serverUrl = 'http://127.0.0.1:8080'
      ..session = sampleSession();
    final auth = _NativeSessionAuth(bridge)..emitRestoreRotation = false;
    final engine = EngineService(
      bridge: bridge,
      sessionStore: store,
      platform: 'android',
    );
    final container = ProviderContainer(
      overrides: [
        authRepositoryProvider.overrideWithValue(auth),
        sessionStoreProvider.overrideWithValue(store),
        engineServiceProvider.overrideWithValue(engine),
      ],
    );
    final gate = Completer<void>();
    addTearDown(() async {
      if (!gate.isCompleted) gate.complete();
      container.dispose();
      await engine.dispose();
    });
    store.writeSessionGate = gate;
    final restoring = container
        .read(sessionControllerProvider.notifier)
        .restore();
    await tester.pump();
    expect(store.writeAttempts, 1);
    await tester.pump(SessionController.restoreTimeout);
    expect(container.read(sessionControllerProvider).failure, isNull);
    gate.complete();
    await tester.pump();
    await restoring;
    expect(
      container.read(sessionControllerProvider).status,
      SessionStatus.signedIn,
    );
    expect(store.session, auth.restoreResult ?? sampleSession());
  });

  for (final successor in [false, true]) {
    testWidgets('stalled rotation cannot block revocation or resurrect a '
        '${successor ? 'successor' : 'signed-out'} session', (tester) async {
      final bridge = FakeEngineBridge();
      final store = FakeSessionStore()..serverUrl = 'http://127.0.0.1:8080';
      final auth = _NativeSessionAuth(bridge);
      final engine = EngineService(
        bridge: bridge,
        sessionStore: store,
        platform: 'android',
      );
      final container = ProviderContainer(
        overrides: [
          authRepositoryProvider.overrideWithValue(auth),
          sessionStoreProvider.overrideWithValue(store),
          engineServiceProvider.overrideWithValue(engine),
        ],
      );
      addTearDown(() async {
        container.dispose();
        await engine.dispose();
      });
      final controller = container.read(sessionControllerProvider.notifier);
      Future<bool> login() => controller.login(
        serverUrl: store.serverUrl!,
        handle: 'alice',
        password: 'password123',
      );

      final signingIn = login();
      await tester.pump();
      expect(await signingIn, isTrue);
      final write = Completer<void>();
      addTearDown(() {
        if (!write.isCompleted) write.complete();
      });
      store.writeSessionGate = write;
      final attempts = store.writeAttempts;
      bridge.emit(
        EngineSessionEvent.rotated(
          sampleSession(refreshToken: 'stalled-rotation'),
        ),
      );
      await tester.pump();
      expect(store.writeAttempts, attempts + 1);

      auth.revoke();
      await tester.pump();
      expect(
        container.read(sessionControllerProvider).status,
        SessionStatus.signedOut,
      );
      expect(
        container.read(sessionControllerProvider).failure?.code,
        RelayErrorCode.unauthorized,
      );
      expect(write.isCompleted, isFalse);

      final next = sampleSession(refreshToken: 'successor');
      Future<bool>? relogin;
      if (successor) {
        auth.loginResult = next;
        relogin = login();
        await tester.pump();
      }
      expect(store.session, isNotNull);
      final clears = store.clearCalls;
      write.complete();
      await tester.pump();
      await engine.flushEvents();
      if (relogin != null) expect(await relogin, isTrue);
      expect(store.clearCalls, clears + 1);
      expect(store.session, successor ? next : isNull);
      expect(
        container.read(sessionControllerProvider).status,
        successor ? SessionStatus.signedIn : SessionStatus.signedOut,
      );
    });
  }
}
