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

ProviderContainer _container(
  FakeAuthRepository auth,
  FakeSessionStore store, {
  EngineService? engine,
}) {
  final container = ProviderContainer(
    overrides: [
      authRepositoryProvider.overrideWithValue(auth),
      sessionStoreProvider.overrideWithValue(store),
      if (engine != null) engineServiceProvider.overrideWithValue(engine),
    ],
  );
  addTearDown(container.dispose);
  return container;
}

void main() {
  test('restore on start refreshes and persists the session', () async {
    final auth = FakeAuthRepository()
      ..restoreResult = sampleSession(refreshToken: 'rotated-token');
    final store = FakeSessionStore()
      ..serverUrl = 'http://10.0.2.2:8080'
      ..session = sampleSession();
    final container = _container(auth, store);

    await container.read(sessionControllerProvider.notifier).restore();

    final state = container.read(sessionControllerProvider);
    expect(state.status, SessionStatus.signedIn);
    expect(state.session?.refreshToken, 'rotated-token');
    expect(store.session?.refreshToken, 'rotated-token');
    expect(auth.restoreCalls, 1);
  });

  test('restore without a stored session signs out', () async {
    final auth = FakeAuthRepository();
    final store = FakeSessionStore();
    final container = _container(auth, store);

    await container.read(sessionControllerProvider.notifier).restore();

    expect(
      container.read(sessionControllerProvider).status,
      SessionStatus.signedOut,
    );
    expect(auth.restoreCalls, 0);
  });

  test('login success stores the session and the server url', () async {
    final auth = FakeAuthRepository();
    final store = FakeSessionStore();
    final container = _container(auth, store);

    final ok = await container
        .read(sessionControllerProvider.notifier)
        .login(
          serverUrl: 'http://10.0.2.2:8080',
          handle: 'alice',
          password: 'password123',
        );

    expect(ok, isTrue);
    final state = container.read(sessionControllerProvider);
    expect(state.status, SessionStatus.signedIn);
    expect(state.session?.userId, 'user-1');
    expect(store.serverUrl, 'http://10.0.2.2:8080');
    expect(store.session, isNotNull);
    expect(auth.lastServerUrl, 'http://10.0.2.2:8080');
    expect(auth.lastPlatform, anyOf('android', 'ios'));
  });

  test('login invalid_credentials keeps the user signed out', () async {
    final auth = FakeAuthRepository()
      ..failures['login'] = failure(RelayErrorCode.invalidCredentials);
    final container = _container(auth, FakeSessionStore());

    final ok = await container
        .read(sessionControllerProvider.notifier)
        .login(
          serverUrl: 'http://127.0.0.1:8080',
          handle: 'alice',
          password: 'wrong',
        );

    expect(ok, isFalse);
    final state = container.read(sessionControllerProvider);
    expect(state.status, SessionStatus.signedOut);
    expect(state.failure?.code, RelayErrorCode.invalidCredentials);
  });

  test('login email_not_verified surfaces the typed failure', () async {
    final auth = FakeAuthRepository()
      ..failures['login'] = failure(RelayErrorCode.emailNotVerified);
    final container = _container(auth, FakeSessionStore());

    await container
        .read(sessionControllerProvider.notifier)
        .login(
          serverUrl: 'http://127.0.0.1:8080',
          handle: 'alice',
          password: 'password123',
        );

    expect(
      container.read(sessionControllerProvider).failure?.code,
      RelayErrorCode.emailNotVerified,
    );
  });

  test('logout clears secure storage and revokes the device', () async {
    final auth = FakeAuthRepository();
    final store = FakeSessionStore()..serverUrl = 'http://127.0.0.1:8080';
    final container = _container(auth, store);
    final controller = container.read(sessionControllerProvider.notifier);

    await controller.login(
      serverUrl: 'http://127.0.0.1:8080',
      handle: 'alice',
      password: 'password123',
    );
    await controller.logout();

    expect(auth.logoutCalls, 1);
    expect(store.session, isNull);
    expect(store.clearCalls, greaterThan(0));
    expect(
      container.read(sessionControllerProvider).status,
      SessionStatus.signedOut,
    );
  });

  test('logout clears storage even when the server call fails', () async {
    final auth = FakeAuthRepository()
      ..failures['logout'] = failure(RelayErrorCode.network);
    final store = FakeSessionStore();
    final container = _container(auth, store);
    final controller = container.read(sessionControllerProvider.notifier);

    await controller.login(
      serverUrl: 'http://127.0.0.1:8080',
      handle: 'alice',
      password: 'password123',
    );
    await controller.logout();

    expect(store.session, isNull);
    expect(
      container.read(sessionControllerProvider).status,
      SessionStatus.signedOut,
    );
  });

  test(
    'restore with rejected credentials clears storage and signs out',
    () async {
      for (final code in [
        RelayErrorCode.unauthorized,
        RelayErrorCode.tokenReused,
        RelayErrorCode.invalidToken,
      ]) {
        final auth = FakeAuthRepository()..failures['restore'] = failure(code);
        final store = FakeSessionStore()..session = sampleSession();
        final container = _container(auth, store);

        await container.read(sessionControllerProvider.notifier).restore();

        final state = container.read(sessionControllerProvider);
        expect(state.status, SessionStatus.signedOut);
        expect(state.failure?.code, code);
        expect(store.session, isNull);
      }
    },
  );

  test('restore with transient network error keeps stored session and sets restoreFailed', () async {
    final auth = FakeAuthRepository()
      ..failures['restore'] = failure(RelayErrorCode.network);
    final stored = sampleSession();
    final store = FakeSessionStore()..session = stored;
    final container = _container(auth, store);

    await container.read(sessionControllerProvider.notifier).restore();

    final state = container.read(sessionControllerProvider);
    expect(state.status, SessionStatus.restoreFailed);
    expect(state.failure?.code, RelayErrorCode.network);
    expect(store.session, stored);
    expect(store.clearCalls, 0);
  });

  test('engine signedOutStream event signs out an active session', () async {
    final bridge = FakeEngineBridge();
    final store = FakeSessionStore();
    final engine = EngineService(
      bridge: bridge,
      sessionStore: store,
      platform: 'android',
    );
    addTearDown(engine.dispose);
    await engine.ensureStarted();

    final auth = FakeAuthRepository();
    final container = _container(auth, store, engine: engine);
    await container
        .read(sessionControllerProvider.notifier)
        .login(
          serverUrl: 'http://127.0.0.1:8080',
          handle: 'alice',
          password: 'password123',
        );
    expect(
      container.read(sessionControllerProvider).status,
      SessionStatus.signedIn,
    );

    bridge.emit(EngineSessionEvent.rotated(sampleSession()));
    await Future<void>.delayed(Duration.zero);
    await engine.flushEvents();

    bridge.emit(const EngineSessionEvent.signedOut());
    await Future<void>.delayed(Duration.zero);
    await engine.flushEvents();
    await Future<void>.delayed(Duration.zero);

    final state = container.read(sessionControllerProvider);
    expect(state.status, SessionStatus.signedOut);
    expect(state.failure?.code, RelayErrorCode.unauthorized);
    expect(store.session, isNull);
  });
}
