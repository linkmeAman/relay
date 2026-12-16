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
    bridge.emit(EngineSessionEvent.rotated(session));
    await beforeLoginReturns?.call();
    return session;
  }

  @override
  Future<StoredSession> restore({
    required String serverUrl,
    required StoredSession session,
  }) async {
    engineIdentity = session.identity;
    return super.restore(serverUrl: serverUrl, session: session);
  }

  void revoke() {
    engineIdentity = null;
    bridge.emit(const EngineSessionEvent.signedOut());
  }

  @override
  Future<void> logout({required String serverUrl}) async {
    revoke();
    await super.logout(serverUrl: serverUrl);
  }
}

Future<void> _tick() => Future<void>.delayed(Duration.zero);

void main() {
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

  test('current revocation before login completion still signs out', () async {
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
}
