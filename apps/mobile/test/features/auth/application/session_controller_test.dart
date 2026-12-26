import 'dart:async';

import 'package:flutter/foundation.dart';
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
  bool Function()? storeMissing,
}) {
  final container = ProviderContainer(
    overrides: [
      authRepositoryProvider.overrideWithValue(auth),
      sessionStoreProvider.overrideWith((ref) {
        if (storeMissing?.call() ?? false) throw StateError('no store');
        return store;
      }),
      if (engine != null) engineServiceProvider.overrideWithValue(engine),
    ],
  );
  addTearDown(container.dispose);
  return container;
}

void main() {
  test('an unconfirmed deletion keeps the signed-in session', () async {
    final auth = FakeAuthRepository()..deletionResult = false;
    final store = FakeSessionStore();
    final container = _container(auth, store);
    final controller = container.read(sessionControllerProvider.notifier);
    await controller.login(
      serverUrl: 'http://127.0.0.1:8080',
      handle: 'alice',
      password: 'password123',
    );
    final before = store.session;
    expect(await controller.deleteAccount('password'), isFalse);
    expect(
      container.read(sessionControllerProvider).status,
      SessionStatus.signedIn,
    );
    expect(store.session, before);
    expect(auth.logoutCalls, 0);
  });
  for (final eventFirst in [true, false]) {
    test(
      'deletion confirmation survives sign-out event first: $eventFirst',
      () async {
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
        final controller = container.read(sessionControllerProvider.notifier);
        await controller.login(
          serverUrl: 'http://127.0.0.1:8080',
          handle: 'alice',
          password: 'password123',
        );
        bridge.emit(EngineSessionEvent.rotated(sampleSession()));
        await Future<void>.delayed(Duration.zero);
        await engine.flushEvents();
        final gate = Completer<void>();
        auth.deletionGate = gate;
        final deletion = controller.deleteAccount('password');
        if (eventFirst) {
          bridge.emit(const EngineSessionEvent.signedOut());
          await Future<void>.delayed(Duration.zero);
          await engine.flushEvents();
          final early = container.read(sessionControllerProvider);
          expect(early.status, SessionStatus.signedOut);
          expect(early.failure?.code, RelayErrorCode.unauthorized);
        }
        gate.complete();
        expect(await deletion, isTrue);
        if (!eventFirst) {
          bridge.emit(const EngineSessionEvent.signedOut());
          await Future<void>.delayed(Duration.zero);
          await engine.flushEvents();
        }
        final state = container.read(sessionControllerProvider);
        expect(state.status, SessionStatus.signedOut);
        expect(state.accountDeleted, isTrue);
        expect(state.failure, isNull);
        expect(store.session, isNull);
      },
    );
  }
  _earlyClearTests();
  _clearNoticeTests();
  _sessionStorageRegressions();
  test('restore on start refreshes and persists the session', () async {
    final auth = FakeAuthRepository()
      ..restoreResult = sampleSession(
        refreshToken: 'rotated-token',
        serverUrl: 'http://10.0.2.2:8080',
      );
    final store = FakeSessionStore()
      ..serverUrl = 'http://10.0.2.2:8080'
      ..session = sampleSession(serverUrl: 'http://10.0.2.2:8080');
    final container = _container(auth, store);

    await container.read(sessionControllerProvider.notifier).restore();

    final state = container.read(sessionControllerProvider);
    expect(state.status, SessionStatus.signedIn);
    expect(state.identity?.userId, 'user-1');
    expect(state.identity?.serverUrl, 'http://10.0.2.2:8080');
    expect(store.session?.refreshToken, 'rotated-token');
    expect(auth.restoreCalls, 1);
  });

  test('restore never sends a session issued by another server', () async {
    final auth = FakeAuthRepository();
    final store = FakeSessionStore()
      ..serverUrl = 'http://127.0.0.1:8080'
      ..session = sampleSession(serverUrl: 'http://10.0.2.2:8080');
    final container = _container(auth, store);

    await container.read(sessionControllerProvider.notifier).restore();

    // Credentials issued by the other server are cleared locally and never
    // sent to this one (`ADR-033` §2).
    expect(auth.restoreCalls, 0);
    expect(store.session, isNull);
    expect(
      container.read(sessionControllerProvider).status,
      SessionStatus.signedOut,
    );
  });

  test('restore without a configured server asks for one', () async {
    final auth = FakeAuthRepository();
    final store = FakeSessionStore()
      ..session = sampleSession(serverUrl: 'http://127.0.0.1:8080');
    final container = _container(auth, store);
    // A release build has no default server, and `flutter test` is always a
    // debug build, so the release default is injected (`ADR-033` §2).
    debugDefaultServerUrlOverride = '';
    addTearDown(() => debugDefaultServerUrlOverride = null);

    await container.read(sessionControllerProvider.notifier).restore();

    final state = container.read(sessionControllerProvider);
    expect(state.status, SessionStatus.signedOut);
    expect(state.serverConfigured, isFalse);
    expect(auth.restoreCalls, 0);
    expect(store.session, isNull);
  });

  test('saveServerUrl is refused while a session is stored', () async {
    final auth = FakeAuthRepository();
    final store = FakeSessionStore()
      ..serverUrl = 'http://127.0.0.1:8080'
      ..session = sampleSession();
    final container = _container(auth, store);

    await container
        .read(sessionControllerProvider.notifier)
        .saveServerUrl('http://10.0.2.2:8080');

    expect(store.serverUrl, 'http://127.0.0.1:8080');
  });

  test('saveServerUrl restarts the engine on the new server', () async {
    final bridge = FakeEngineBridge();
    final store = FakeSessionStore()..serverUrl = 'http://127.0.0.1:8080';
    final engine = EngineService(
      bridge: bridge,
      sessionStore: store,
      platform: 'android',
    );
    addTearDown(engine.dispose);
    await engine.ensureStarted();
    final container = _container(FakeAuthRepository(), store, engine: engine);

    await container
        .read(sessionControllerProvider.notifier)
        .saveServerUrl('http://10.0.2.2:8080');

    expect(bridge.calls, [
      'init',
      'start:http://127.0.0.1:8080',
      'sessionStream',
      'shutdown',
      'start:http://10.0.2.2:8080',
      'sessionStream',
    ]);
    expect(store.serverUrl, 'http://10.0.2.2:8080');
    expect(engine.currentServerUrl, 'http://10.0.2.2:8080');
  });

  test('a session issued by another server is cleared, never sent', () async {
    final auth = FakeAuthRepository();
    final store = FakeSessionStore()
      ..serverUrl = 'http://server-b:8080'
      ..session = sampleSession(serverUrl: 'http://server-a:8080');
    final container = _container(auth, store);

    await container.read(sessionControllerProvider.notifier).restore();

    final state = container.read(sessionControllerProvider);
    expect(state.status, SessionStatus.signedOut);
    expect(store.session, isNull);
    expect(auth.restoreCalls, 0);
  });

  test('restore without a server asks for one instead of failing', () async {
    final auth = FakeAuthRepository();
    final store = FakeSessionStore()
      ..serverUrl = ''
      ..session = sampleSession(serverUrl: 'http://server-a:8080');
    final container = _container(auth, store);

    await container.read(sessionControllerProvider.notifier).restore();

    final state = container.read(sessionControllerProvider);
    expect(state.status, SessionStatus.signedOut);
    expect(state.serverConfigured, isFalse);
    expect(auth.restoreCalls, 0);
  });

  test('saving a server is refused while a session is stored', () async {
    final auth = FakeAuthRepository();
    final store = FakeSessionStore()
      ..serverUrl = 'http://server-a:8080'
      ..session = sampleSession(serverUrl: 'http://server-a:8080');
    final container = _container(auth, store);

    await container
        .read(sessionControllerProvider.notifier)
        .saveServerUrl('http://server-b:8080');

    expect(store.serverUrl, 'http://server-a:8080');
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
    expect(state.identity?.userId, 'user-1');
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
    expect(auth.signedOutSessions, ['session-1']);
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
        final store = FakeSessionStore()
          ..serverUrl = 'http://127.0.0.1:8080'
          ..session = sampleSession();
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
    final store = FakeSessionStore()
      ..serverUrl = 'http://127.0.0.1:8080'
      ..session = stored;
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

  // testWidgets runs the body in fake time, so the 10 s timeout is pumped
  // rather than waited for.
  for (final sessionRead in [true, false]) {
    testWidgets('a stalled ${sessionRead ? 'session' : 'server URL'} read '
        'times out and ignores its late result', (tester) async {
      final store = _GatedReadStore(sessionRead: sessionRead)
        ..session = sampleSession()
        ..serverUrl = 'http://127.0.0.1:8080';
      final auth = FakeAuthRepository();
      final container = _container(auth, store);
      final restoring = container
          .read(sessionControllerProvider.notifier)
          .restore();
      await tester.pump();
      await tester.pump(SessionController.restoreTimeout);
      await restoring;
      final failed = container.read(sessionControllerProvider);
      expect(failed.status, SessionStatus.restoreFailed);
      expect(failed.failure?.code, RelayErrorCode.network);
      store.gate.complete();
      await tester.pump();
      expect(container.read(sessionControllerProvider), same(failed));
      expect(auth.restoreCalls, 0);
      expect(store.writeCalls, 0);
      expect(store.clearCalls, 0);
    });
  }

  testWidgets('a restore that hangs fails with network after 10 s', (
    tester,
  ) async {
    final auth = FakeAuthRepository()..restoreGate = Completer<void>();
    final store = FakeSessionStore()..session = sampleSession();
    final container = _container(auth, store);
    final controller = container.read(sessionControllerProvider.notifier);

    unawaited(controller.restore());
    await tester.pump(const Duration(seconds: 9));
    expect(
      container.read(sessionControllerProvider).status,
      SessionStatus.unknown,
    );

    await tester.pump(const Duration(seconds: 1));
    final state = container.read(sessionControllerProvider);
    expect(state.status, SessionStatus.restoreFailed);
    expect(state.failure?.code, RelayErrorCode.network);
    expect(store.session, isNotNull);
    expect(store.clearCalls, 0);
  });

  testWidgets('a restore result after the timeout keeps restore failed but '
      'does not persist a stale rotated session', (tester) async {
    final auth = FakeAuthRepository()
      ..restoreGate = Completer<void>()
      ..restoreResult = sampleSession(refreshToken: 'rotated-token');
    final store = FakeSessionStore()..session = sampleSession();
    final container = _container(auth, store);

    unawaited(container.read(sessionControllerProvider.notifier).restore());
    await tester.pump(SessionController.restoreTimeout);
    auth.restoreGate!.complete();
    await tester.pump();

    expect(
      container.read(sessionControllerProvider).status,
      SessionStatus.restoreFailed,
    );
    // V2-FIX #8: a stale restore must not write secure storage.
    expect(store.session?.refreshToken, isNot('rotated-token'));
    expect(store.writeCalls, 0);
  });

  for (final signInAgain in [false, true]) {
    testWidgets(
      'late restore cannot overwrite ${signInAgain ? "a new account" : "sign-out"}',
      (tester) async {
        final gate = Completer<void>();
        final auth = FakeAuthRepository()
          ..restoreGate = gate
          ..restoreResult = sampleSession(refreshToken: 'stale');
        final store = FakeSessionStore()..session = sampleSession();
        final container = _container(auth, store);
        final controller = container.read(sessionControllerProvider.notifier);
        unawaited(controller.restore());
        await tester.pump(SessionController.restoreTimeout);
        await controller.logout();
        expect(auth.logoutCalls, 1);
        if (signInAgain) {
          auth.loginResult = sampleSession(refreshToken: 'new-account');
          await controller.login(
            serverUrl: 'http://127.0.0.1:8080',
            handle: 'bob',
            password: 'password123',
          );
        }
        final writes = store.writeCalls;
        gate.complete();
        await tester.pump();
        expect(store.writeCalls, writes);
        expect(
          store.session?.refreshToken,
          signInAgain ? 'new-account' : isNull,
        );
        expect(
          container.read(sessionControllerProvider).status,
          signInAgain ? SessionStatus.signedIn : SessionStatus.signedOut,
        );
      },
    );
  }

  test('logout from restoreFailed revokes the stored session', () async {
    final auth = FakeAuthRepository()
      ..failures['restore'] = failure(RelayErrorCode.network);
    final store = FakeSessionStore()..session = sampleSession();
    final container = _container(auth, store);
    final controller = container.read(sessionControllerProvider.notifier);
    await controller.restore();
    expect(container.read(sessionControllerProvider).identity, isNull);
    await controller.logout();
    expect(auth.logoutCalls, 1);
    expect(auth.signedOutSessions, ['session-1']);
    expect(store.session, isNull);
  });

  testWidgets('retry after a timeout restores the session', (tester) async {
    final auth = FakeAuthRepository()..restoreGate = Completer<void>();
    final store = FakeSessionStore()..session = sampleSession();
    final container = _container(auth, store);
    final controller = container.read(sessionControllerProvider.notifier);

    unawaited(controller.restore());
    await tester.pump(SessionController.restoreTimeout);
    auth.restoreGate!.complete();
    auth.restoreGate = null;
    await tester.pump();

    await controller.restore();
    expect(
      container.read(sessionControllerProvider).status,
      SessionStatus.signedIn,
    );
  });

  group('credentials stay out of session state (F7)', () {
    test('a signed-in state names the session without its tokens', () async {
      final auth = FakeAuthRepository()
        ..loginResult = sampleSession(refreshToken: 'secret-refresh-token');
      final store = FakeSessionStore();
      final container = _container(auth, store);

      await container
          .read(sessionControllerProvider.notifier)
          .login(
            serverUrl: 'http://127.0.0.1:8080',
            handle: 'alice',
            password: 'password123',
          );

      final state = container.read(sessionControllerProvider);
      expect(state.status, SessionStatus.signedIn);
      // Typed as the credential-free identity, which has no token field.
      final SessionIdentity? identity = state.identity;
      expect(identity, isNot(isA<StoredSession>()));
      expect(identity?.userId, 'user-1');
      expect(identity?.serverUrl, 'http://127.0.0.1:8080');
      expect(() => (state as dynamic).session, throwsNoSuchMethodError);
      expect(() => (identity as dynamic).refreshToken, throwsNoSuchMethodError);
      expect(identity.toString(), isNot(contains('secret-refresh-token')));
      // Secure storage still holds it, for the engine on the next start.
      expect(store.session?.refreshToken, 'secret-refresh-token');
    });
  });

  group('sign-out while the server is unreachable (F4)', () {
    test('ends the session in the app, the engine and storage', () async {
      final bridge = FakeEngineBridge();
      final store = FakeSessionStore()..serverUrl = 'http://127.0.0.1:8080';
      final engine = EngineService(
        bridge: bridge,
        sessionStore: store,
        platform: 'android',
      );
      addTearDown(engine.dispose);
      await engine.ensureStarted();
      // This engine still holds the session after the failed revoke.
      final auth = FakeAuthRepository()
        ..failures['logout'] = failure(RelayErrorCode.network)
        ..engineIdentity = sampleSession().identity;
      final container = _container(auth, store, engine: engine);
      final controller = container.read(sessionControllerProvider.notifier);
      await controller.login(
        serverUrl: 'http://127.0.0.1:8080',
        handle: 'alice',
        password: 'password123',
      );
      bridge.emit(EngineSessionEvent.rotated(sampleSession()));
      await Future<void>.delayed(Duration.zero);
      await engine.flushEvents();
      // The engine rotates once more just before sign-out; that write is
      // still running when the revoke fails.
      final writing = Completer<void>();
      store.writeSessionGate = writing;
      bridge.emit(
        EngineSessionEvent.rotated(sampleSession(refreshToken: 'late-token')),
      );
      await Future<void>.delayed(Duration.zero);

      final signingOut = controller.logout();
      await Future<void>.delayed(Duration.zero);
      writing.complete();
      await signingOut;
      await engine.flushEvents();

      expect(auth.logoutCalls, 1);
      final state = container.read(sessionControllerProvider);
      expect(state.status, SessionStatus.signedOut);
      expect(state.identity, isNull);
      expect(store.session, isNull);
      // The engine was restarted, which drops its in-memory credentials and
      // stops the sync driver.
      expect(bridge.calls.skip(3), [
        'shutdown',
        'start:http://127.0.0.1:8080',
        'sessionStream',
      ]);
    });

    test(
      'a native sign-out before a failed revoke still leaves the app',
      () async {
        final bridge = FakeEngineBridge();
        final store = FakeSessionStore()..serverUrl = 'http://127.0.0.1:8080';
        final engine = EngineService(
          bridge: bridge,
          sessionStore: store,
          platform: 'android',
        );
        addTearDown(engine.dispose);
        await engine.ensureStarted();
        final auth = FakeAuthRepository();
        final container = _container(auth, store, engine: engine);
        final controller = container.read(sessionControllerProvider.notifier);
        await controller.login(
          serverUrl: 'http://127.0.0.1:8080',
          handle: 'alice',
          password: 'password123',
        );
        bridge.emit(EngineSessionEvent.rotated(sampleSession()));
        await Future<void>.delayed(Duration.zero);
        await engine.flushEvents();
        // The engine signs out locally first, then the revoke can't reach the
        // server.
        auth.failures['logout'] = failure(RelayErrorCode.network);
        auth.onLogout = () {
          auth.engineIdentity = null;
          bridge.emit(const EngineSessionEvent.signedOut());
        };

        await controller.logout();
        await Future<void>.delayed(Duration.zero);
        await engine.flushEvents();

        final state = container.read(sessionControllerProvider);
        expect(state.status, SessionStatus.signedOut);
        expect(state.identity, isNull);
        expect(store.session, isNull);
        expect(bridge.calls, isNot(contains('shutdown')));
      },
    );

    // Stopping the engine is no sign-out for it, so the drafts would stay.
    test('the engine signs out by itself when the address is unreadable '
        '(ADR-061)', () async {
      final bridge = FakeEngineBridge();
      final store = _ThrowingUrlReadStore()
        ..serverUrl = 'http://127.0.0.1:8080';
      final engine = EngineService(
        bridge: bridge,
        sessionStore: store,
        platform: 'android',
      );
      addTearDown(engine.dispose);
      await engine.ensureStarted();
      final auth = FakeAuthRepository();
      final container = _container(auth, store, engine: engine);
      final controller = container.read(sessionControllerProvider.notifier);
      await controller.login(
        serverUrl: 'http://127.0.0.1:8080',
        handle: 'alice',
        password: 'password123',
      );
      auth.engineIdentity = sampleSession().identity;
      StoredSession? storedAtSignOut;
      auth.onEngineSignOut = () {
        storedAtSignOut = store.session;
        auth.engineIdentity = null;
        bridge.emit(const EngineSessionEvent.signedOut());
      };
      // The engine signs out before it tells the server, which it can't reach.
      auth.failures['engineSignOut'] = failure(RelayErrorCode.network);
      store.throwOnReadUrl = true;

      await controller.logout();
      await engine.flushEvents();

      expect(auth.logoutCalls, 0);
      expect(auth.engineSignOutCalls, 1);
      expect(auth.signedOutSessions, ['session-1']);
      expect(storedAtSignOut, isNotNull);
      expect(store.session, isNull);
      expect(bridge.calls, isNot(contains('shutdown')));
      expect(
        container.read(sessionControllerProvider).status,
        SessionStatus.signedOut,
      );
    });

    for (final (name, engineAnswers) in [
      ('a server that never answers', true),
      ('an engine that never answers', false),
    ]) {
      testWidgets('$name does not hold up a sign-out with an unreadable '
          'address', (tester) async {
        final bridge = FakeEngineBridge();
        final store = _ThrowingUrlReadStore()
          ..serverUrl = 'http://127.0.0.1:8080';
        final engine = EngineService(
          bridge: bridge,
          sessionStore: store,
          platform: 'android',
        );
        addTearDown(() => tester.runAsync(engine.dispose));
        await engine.ensureStarted();
        final auth = FakeAuthRepository();
        final container = _container(auth, store, engine: engine);
        final controller = container.read(sessionControllerProvider.notifier);
        await controller.login(
          serverUrl: 'http://127.0.0.1:8080',
          handle: 'alice',
          password: 'password123',
        );
        auth
          ..engineIdentity = sampleSession().identity
          ..engineSignOutGate = Completer<void>()
          ..onEngineSignOut = () {
            if (!engineAnswers) return;
            auth.engineIdentity = null;
            bridge.emit(const EngineSessionEvent.signedOut());
          };
        store.throwOnReadUrl = true;
        var left = false;
        unawaited(controller.logout().then((_) => left = true));
        await tester.pump();

        if (!engineAnswers) {
          expect(left, isFalse);
          await tester.pump(SessionController.engineSignOutLimit);
          // Cancelling the old native stream completes outside the fake clock.
          await tester.runAsync(() => Future<void>.delayed(Duration.zero));
          await tester.pump();
        }
        expect(left, isTrue);
        expect(auth.engineSignOutCalls, 1);
        expect(store.session, isNull);
        expect(
          bridge.calls.where((call) => call == 'shutdown'),
          hasLength(engineAnswers ? 0 : 1),
        );
        expect(
          container.read(sessionControllerProvider).status,
          SessionStatus.signedOut,
        );
      });
    }

    group('a sign-out that is overtaken', () {
      const server = 'http://127.0.0.1:8080';
      late FakeEngineBridge bridge;
      late _ThrowingUrlReadStore store;
      late _NextAccountAuth auth;
      late ProviderContainer container;
      late SessionController controller;
      var storeMissing = false;

      SessionState state() => container.read(sessionControllerProvider);
      int stops() => bridge.calls.where((call) => call == 'shutdown').length;

      Future<bool> login(String handle) => controller.login(
        serverUrl: server,
        handle: handle,
        password: 'password123',
      );

      /// [stored] leaves alice's session to a restore.
      Future<void> signIn(WidgetTester tester, {bool stored = false}) async {
        bridge = FakeEngineBridge();
        store = _ThrowingUrlReadStore()..serverUrl = server;
        if (stored) store.session = sampleSession();
        final engine = EngineService(
          bridge: bridge,
          sessionStore: store,
          platform: 'android',
        );
        addTearDown(() => tester.runAsync(engine.dispose));
        await engine.ensureStarted();
        auth = _NextAccountAuth(stops);
        storeMissing = false;
        container = _container(
          auth,
          store,
          engine: engine,
          storeMissing: () => storeMissing,
        );
        controller = container.read(sessionControllerProvider.notifier);
        if (stored) return;
        await login('alice');
        auth.engineIdentity = sampleSession().identity;
      }

      Future<void> passLimit(WidgetTester tester) async {
        await tester.pump(SessionController.engineSignOutLimit);
        // Cancelling the old native stream completes outside the fake clock.
        await tester.runAsync(() => Future<void>.delayed(Duration.zero));
        await tester.pump();
      }

      testWidgets('has one limit in the engine, also while the first look at '
          'the session hangs', (tester) async {
        await signIn(tester);
        store.throwOnReadUrl = true;
        final gate = auth.identityGate = Completer<void>();
        var left = false;
        unawaited(controller.logout().then((_) => left = true));
        await tester.pump();
        expect(left, isFalse);

        await passLimit(tester);
        expect(left, isTrue);
        expect(state().status, SessionStatus.signedOut);
        expect(store.session, isNull);
        expect(stops(), 1);

        // The answer comes when the engine may hold the next account.
        gate.complete();
        await tester.pump();
        expect(auth.engineSignOutCalls, 0);
      });

      testWidgets('has one limit in the engine, also while the second look at '
          'the session hangs', (tester) async {
        await signIn(tester);
        store.throwOnReadUrl = true;
        auth.onEngineSignOut = () {
          auth.identityGate = Completer<void>();
          bridge.emit(const EngineSessionEvent.signedOut());
        };
        var left = false;
        unawaited(controller.logout().then((_) => left = true));
        await tester.pump();
        expect(auth.engineSignOutCalls, 1);
        expect(left, isFalse);

        await passLimit(tester);
        expect(left, isTrue);
        expect(state().status, SessionStatus.signedOut);
        expect(stops(), 1);
      });

      testWidgets('is over in the engine before the next sign-in reaches '
          'it', (tester) async {
        await signIn(tester);
        store.throwOnReadUrl = true;
        final gate = auth.engineSignOutGate = Completer<void>();
        unawaited(controller.logout());
        await tester.pump();
        expect(auth.engineSignOutCalls, 1);
        store.throwOnReadUrl = false;

        unawaited(login('bob'));
        await tester.pump();
        expect(auth.stopsBefore, isEmpty);

        await passLimit(tester);
        expect(auth.stopsBefore, [1]);
        expect(state().status, SessionStatus.signedIn);

        gate.complete();
        await tester.pump();
        expect(stops(), 1);
        expect(state().status, SessionStatus.signedIn);
      });

      testWidgets('wins over a retry while the engine ends the session', (
        tester,
      ) async {
        await signIn(tester);
        store.throwOnReadUrl = true;
        final gate = auth.engineSignOutGate = Completer<void>();
        unawaited(controller.logout());
        await tester.pump();
        expect(auth.engineSignOutCalls, 1);
        store.throwOnReadUrl = false;

        unawaited(controller.restore());
        await tester.pump();
        await passLimit(tester);
        gate.complete();
        await tester.pump();

        expect(auth.restoreCalls, 0);
        expect(stops(), 1);
        expect(store.session, isNull);
        expect(state().status, SessionStatus.signedOut);
      });

      /// The restore-failure screen, with alice's session still in the engine.
      Future<void> failRestore(WidgetTester tester) async {
        await signIn(tester, stored: true);
        auth.failures['restore'] = failure(RelayErrorCode.network);
        await controller.restore();
        expect(state().status, SessionStatus.restoreFailed);
        auth
          ..failures.clear()
          ..engineIdentity = sampleSession().identity;
      }

      testWidgets('names the session that the engine says it holds', (
        tester,
      ) async {
        await signIn(tester);
        auth.engineIdentity = const SessionIdentity(
          userId: 'user-1',
          deviceId: 'device-1',
          sessionId: 'held',
        );
        store.throwOnReadUrl = true;
        auth.onEngineSignOut = () => auth.engineIdentity = null;
        unawaited(controller.logout());
        await tester.pump();

        expect(auth.signedOutSessions, ['held']);
        expect(stops(), 0);
        expect(state().status, SessionStatus.signedOut);
      });

      testWidgets('names the session it knows when the engine does not say '
          'which one it holds', (tester) async {
        for (final known in [true, false]) {
          await signIn(tester);
          if (!known) {
            await failRestore(tester);
            store.readFails = true;
          }
          store.throwOnReadUrl = true;
          auth.identityGate = Completer<void>()
            ..future.ignore()
            ..completeError(StateError('unreadable'));
          unawaited(controller.logout());
          await tester.pump();
          await tester.runAsync(() => Future<void>.delayed(Duration.zero));
          await tester.pump();

          expect(auth.signedOutSessions, known ? ['session-1'] : isEmpty);
          expect(stops(), 1);
          expect(store.session, isNull);
          expect(state().status, SessionStatus.signedOut);
        }
      });

      testWidgets('goes on when the engine call throws at once', (
        tester,
      ) async {
        await failRestore(tester);
        store.throwOnReadUrl = true;
        auth.engineSignOutError = StateError('at once');
        Object? thrown;
        unawaited(
          controller.logout().catchError((Object error) {
            thrown = error;
          }),
        );
        await tester.pump();
        await tester.runAsync(() => Future<void>.delayed(Duration.zero));
        await tester.pump();

        expect(thrown, isNull);
        expect(stops(), 1);
        expect(store.session, isNull);
        expect(state().status, SessionStatus.signedOut);
        expect(state().busy, isFalse);
      });

      testWidgets('that breaks off gives both buttons back', (tester) async {
        await failRestore(tester);
        storeMissing = true;
        container.invalidate(sessionStoreProvider);
        await expectLater(controller.logout(), throwsA(anything));

        expect(state().status, SessionStatus.restoreFailed);
        expect(state().failure?.code, RelayErrorCode.network);
        expect(state().busy, isFalse);
        expect(store.session, isNotNull);

        // Both work again.
        storeMissing = false;
        container.invalidate(sessionStoreProvider);
        auth.failures['restore'] = failure(RelayErrorCode.storage);
        await controller.restore();
        expect(auth.restoreCalls, 2);
        auth.onLogout = () => auth.engineIdentity = null;
        await controller.logout();
        expect(auth.logoutCalls, 1);
        expect(store.session, isNull);
        expect(state().status, SessionStatus.signedOut);
      });

      for (final slow in ['session read', 'address read', 'clearing']) {
        testWidgets('wins over a retry during its $slow', (tester) async {
          await failRestore(tester);
          expect(auth.restoreCalls, 1);
          auth.onLogout = () => auth.engineIdentity = null;

          final gate = Completer<void>();
          switch (slow) {
            case 'session read':
              store.readGate = gate;
            case 'address read':
              store.urlGate = gate;
            default:
              store.clearGate = gate;
          }
          unawaited(controller.logout());
          await tester.pump();
          if (slow != 'clearing') {
            // Both buttons of the screen are off meanwhile.
            expect(state().status, SessionStatus.restoreFailed);
            expect(state().busy, isTrue);
          }
          unawaited(controller.restore());
          await tester.pump();
          gate.complete();
          await tester.pump();

          expect(auth.logoutCalls, 1);
          expect(auth.restoreCalls, 1);
          expect(store.session, isNull);
          expect(state().status, SessionStatus.signedOut);
          expect(state().busy, isFalse);

          // Only while it runs: a later start of the app restores as before.
          store.session = sampleSession();
          await controller.restore();
          expect(auth.restoreCalls, 2);
          expect(state().status, SessionStatus.signedIn);
        });
      }

      testWidgets('leaves the engine alone when the server answers after the '
          'next sign-in', (tester) async {
        await signIn(tester);
        final gate = auth.logoutGate = Completer<void>();
        auth.failures['logout'] = failure(RelayErrorCode.network);
        unawaited(controller.logout());
        await tester.pump();
        final next = login('bob');
        await tester.pump();
        expect(await next, isTrue);
        // The old sign-out has given way, so it holds up no restore either.
        await controller.restore();
        expect(auth.restoreCalls, 1);

        gate.complete();
        await passLimit(tester);
        expect(auth.engineSignOutCalls, 0);
        expect(stops(), 0);
        expect(state().status, SessionStatus.signedIn);
      });

      testWidgets('leaves `busy` to a sign-in that is still under way', (
        tester,
      ) async {
        await signIn(tester);
        final gate = auth.logoutGate = Completer<void>();
        unawaited(controller.logout());
        await tester.pump();
        final server = auth.loginGate = Completer<void>();
        final next = login('bob');
        await tester.pump();
        expect(state().busy, isTrue);

        gate.complete();
        await tester.pump();
        expect(state().busy, isTrue);

        server.complete();
        await tester.pump();
        expect(await next, isTrue);
        expect(state().busy, isFalse);
      });

      for (final slow in ['session', 'address']) {
        testWidgets('leaves the engine alone when the stored $slow is read '
            'after the next sign-in', (tester) async {
          await signIn(tester);
          // Forced: the engine reports it, the user signs out all the same.
          auth.engineIdentity = null;
          bridge.emit(const EngineSessionEvent.signedOut());
          await tester.pump();
          expect(state().status, SessionStatus.signedOut);
          store.session = sampleSession();
          final gate = Completer<void>();
          slow == 'session' ? store.readGate = gate : store.urlGate = gate;
          unawaited(controller.logout());
          await tester.pump();

          final next = login('bob');
          await tester.pump();
          expect(await next, isTrue);
          auth.engineIdentity = sampleSession().identity;

          gate.complete();
          await passLimit(tester);
          expect(auth.logoutCalls, 0);
          expect(auth.engineSignOutCalls, 0);
          expect(stops(), 0);
          expect(store.session, isNotNull);
          expect(state().status, SessionStatus.signedIn);
        });
      }

      testWidgets('by a second tap still signs out', (tester) async {
        await signIn(tester);
        auth.onLogout = () {
          auth.engineIdentity = null;
          bridge.emit(const EngineSessionEvent.signedOut());
        };
        final first = store.urlGate = Completer<void>();
        unawaited(controller.logout());
        await tester.pump();
        final second = store.urlGate = Completer<void>();
        unawaited(controller.logout());
        await tester.pump();

        first.complete();
        await tester.pump();
        // The engine's own report is still part of the second sign-out.
        bridge.emit(const EngineSessionEvent.signedOut());
        await tester.pump();
        second.complete();
        await tester.pump();

        expect(auth.logoutCalls, 1);
        expect(store.session, isNull);
        expect(state().status, SessionStatus.signedOut);
        expect(state().failure, isNull);
      });
    });

    test('a revoked session does not restart the engine', () async {
      final bridge = FakeEngineBridge();
      final store = FakeSessionStore()..serverUrl = 'http://127.0.0.1:8080';
      final engine = EngineService(
        bridge: bridge,
        sessionStore: store,
        platform: 'android',
      );
      addTearDown(engine.dispose);
      await engine.ensureStarted();
      final auth = FakeAuthRepository();
      final container = _container(auth, store, engine: engine);
      final controller = container.read(sessionControllerProvider.notifier);
      await controller.login(
        serverUrl: 'http://127.0.0.1:8080',
        handle: 'alice',
        password: 'password123',
      );

      await controller.logout();

      expect(auth.logoutCalls, 1);
      expect(store.session, isNull);
      expect(bridge.calls, isNot(contains('shutdown')));
    });
  });

  group('an offline cold start keeps the session the engine held (F2)', () {
    test('a network restore failure opens signed in', () async {
      final stored = sampleSession(serverUrl: 'http://127.0.0.1:8080');
      final auth = FakeAuthRepository()
        ..failures['restore'] = failure(RelayErrorCode.network)
        ..engineIdentity = stored.identity;
      final store = FakeSessionStore()
        ..serverUrl = 'http://127.0.0.1:8080'
        ..session = stored;
      final container = _container(auth, store);

      await container.read(sessionControllerProvider.notifier).restore();

      final state = container.read(sessionControllerProvider);
      expect(state.status, SessionStatus.signedIn);
      expect(state.identity?.userId, stored.userId);
      expect(state.identity?.serverUrl, 'http://127.0.0.1:8080');
      expect(store.session, stored);
    });

    test('a server error with no engine session still offers retry', () async {
      final auth = FakeAuthRepository()
        ..failures['restore'] = failure(RelayErrorCode.internal);
      final store = FakeSessionStore()
        ..serverUrl = 'http://127.0.0.1:8080'
        ..session = sampleSession();
      final container = _container(auth, store);

      await container.read(sessionControllerProvider.notifier).restore();

      expect(
        container.read(sessionControllerProvider).status,
        SessionStatus.restoreFailed,
      );
    });

    test(
      'a rate_limited restore keeps the stored session and offers retry',
      () async {
        final stored = sampleSession(serverUrl: 'http://127.0.0.1:8080');
        final auth = FakeAuthRepository()
          ..failures['restore'] = failure(RelayErrorCode.rateLimited);
        final store = FakeSessionStore()
          ..serverUrl = 'http://127.0.0.1:8080'
          ..session = stored;
        final container = _container(auth, store);

        await container.read(sessionControllerProvider.notifier).restore();

        final state = container.read(sessionControllerProvider);
        expect(state.status, SessionStatus.restoreFailed);
        expect(state.failure?.code, RelayErrorCode.rateLimited);
        expect(store.session, stored);
      },
    );

    test(
      'a rate_limited restore with the engine session opens signed in',
      () async {
        final stored = sampleSession(serverUrl: 'http://127.0.0.1:8080');
        final auth = FakeAuthRepository()
          ..failures['restore'] = failure(RelayErrorCode.rateLimited)
          ..engineIdentity = stored.identity;
        final store = FakeSessionStore()
          ..serverUrl = 'http://127.0.0.1:8080'
          ..session = stored;
        final container = _container(auth, store);

        await container.read(sessionControllerProvider.notifier).restore();

        final state = container.read(sessionControllerProvider);
        expect(state.status, SessionStatus.signedIn);
        expect(state.identity?.userId, stored.userId);
        expect(state.identity?.serverUrl, 'http://127.0.0.1:8080');
        expect(store.session, stored);
      },
    );

    test('an engine holding another account is not trusted', () async {
      final auth = FakeAuthRepository()
        ..failures['restore'] = failure(RelayErrorCode.network)
        ..engineIdentity = const SessionIdentity(
          userId: 'user-2',
          deviceId: 'device-1',
          sessionId: 'session-1',
        );
      final store = FakeSessionStore()
        ..serverUrl = 'http://127.0.0.1:8080'
        ..session = sampleSession();
      final container = _container(auth, store);

      await container.read(sessionControllerProvider.notifier).restore();

      expect(
        container.read(sessionControllerProvider).status,
        SessionStatus.restoreFailed,
      );
    });
  });

  group('a session kept offline still ends when the engine revokes it '
      '(CE-043)', () {
    late FakeEngineBridge bridge;
    late EngineService engine;
    final stored = sampleSession(serverUrl: 'http://127.0.0.1:8080');

    Future<void> deliver(EngineSessionEvent event) async {
      bridge.emit(event);
      await Future<void>.delayed(Duration.zero);
      await engine.flushEvents();
      await Future<void>.delayed(Duration.zero);
    }

    Future<void> coldStart(FakeSessionStore store) async {
      bridge = FakeEngineBridge();
      engine = EngineService(
        bridge: bridge,
        sessionStore: store,
        platform: 'android',
        retryDelay: (_) async {},
      );
      addTearDown(engine.dispose);
      await engine.ensureStarted();
      // The engine's session stream starts with its current state: signed
      // out, since nothing has been restored yet.
      await engine.flushEvents();
    }

    for (final cause in ['a rejected refresh', 'close code 4002']) {
      test('$cause after an offline cold start signs out for good', () async {
        final store = FakeSessionStore()
          ..serverUrl = 'http://127.0.0.1:8080'
          ..session = stored;
        await coldStart(store);
        final auth = FakeAuthRepository()
          ..failures['restore'] = failure(RelayErrorCode.network)
          ..engineIdentity = stored.identity;
        final container = _container(auth, store, engine: engine);
        await container.read(sessionControllerProvider.notifier).restore();
        expect(
          container.read(sessionControllerProvider).status,
          SessionStatus.signedIn,
        );
        expect(store.session, stored);

        // Connectivity returns and the server refuses the credential; the
        // engine drops it and reports the sign-out.
        auth.engineIdentity = null;
        await deliver(const EngineSessionEvent.signedOut());

        final state = container.read(sessionControllerProvider);
        expect(state.status, SessionStatus.signedOut);
        expect(state.identity, isNull);
        expect(state.failure?.code, RelayErrorCode.unauthorized);
        expect(store.session, isNull);

        // The revoked session does not come back on the next start.
        final restarted = _container(auth, store, engine: engine);
        await restarted.read(sessionControllerProvider.notifier).restore();
        expect(
          restarted.read(sessionControllerProvider).status,
          SessionStatus.signedOut,
        );
        expect(auth.restoreCalls, 1);
      });
    }

    test(
      'a sign-out during the offline restore never opens signed in',
      () async {
        final store = FakeSessionStore()
          ..serverUrl = 'http://127.0.0.1:8080'
          ..session = stored;
        await coldStart(store);
        // The engine still held the session when asked, then signed it out
        // before the app registered it.
        final auth =
            _SignOutAfterWhoami(
                () => deliver(const EngineSessionEvent.signedOut()),
              )
              ..failures['restore'] = failure(RelayErrorCode.network)
              ..engineIdentity = stored.identity;
        final container = _container(auth, store, engine: engine);

        await container.read(sessionControllerProvider.notifier).restore();

        final state = container.read(sessionControllerProvider);
        expect(state.status, SessionStatus.signedOut);
        expect(state.failure?.code, RelayErrorCode.unauthorized);
        expect(store.session, isNull);
        expect(engine.hasRetainedSession, isFalse);
      },
    );

    test('a sign-out reaches the app when storage will not delete', () async {
      final store = _ThrowingClearStore()..serverUrl = 'http://127.0.0.1:8080';
      bridge = FakeEngineBridge();
      engine = EngineService(
        bridge: bridge,
        sessionStore: store,
        platform: 'android',
        retryDelay: (_) async {},
      );
      addTearDown(engine.dispose);
      await engine.ensureStarted();
      final container = _container(FakeAuthRepository(), store, engine: engine);
      await container
          .read(sessionControllerProvider.notifier)
          .login(
            serverUrl: 'http://127.0.0.1:8080',
            handle: 'alice',
            password: 'password123',
          );
      await deliver(EngineSessionEvent.rotated(sampleSession()));
      expect(
        container.read(sessionControllerProvider).status,
        SessionStatus.signedIn,
      );

      store.throwOnClear = true;
      await deliver(const EngineSessionEvent.signedOut());

      final state = container.read(sessionControllerProvider);
      expect(state.status, SessionStatus.signedOut);
      expect(state.identity, isNull);
      expect(state.failure?.code, RelayErrorCode.unauthorized);
      expect(state.credentialsNotCleared, isTrue);
      expect(store.session, isNotNull);
    });
  });

  test(
    'a rotated session storage refuses shows in session state (F8)',
    () async {
      final bridge = FakeEngineBridge();
      final store = _ThrowingWriteStore()..serverUrl = 'http://127.0.0.1:8080';
      final engine = EngineService(
        bridge: bridge,
        sessionStore: store,
        platform: 'android',
        retryDelay: (_) async {},
      );
      addTearDown(engine.dispose);
      await engine.ensureStarted();
      final container = _container(FakeAuthRepository(), store, engine: engine);
      await container
          .read(sessionControllerProvider.notifier)
          .login(
            serverUrl: 'http://127.0.0.1:8080',
            handle: 'alice',
            password: 'password123',
          );
      expect(
        container.read(sessionControllerProvider).credentialsUnsaved,
        false,
      );

      store.throwOnWriteSession = true;
      bridge.emit(EngineSessionEvent.rotated(sampleSession()));
      await Future<void>.delayed(Duration.zero);
      await engine.flushEvents();
      await Future<void>.delayed(Duration.zero);

      final state = container.read(sessionControllerProvider);
      expect(state.status, SessionStatus.signedIn);
      expect(state.credentialsUnsaved, isTrue);
      expect(store.session, isNull);
    },
  );
}

void _sessionStorageRegressions() {
  // Regression: a restore write already in flight must not land after a login
  // that finished later and overwrite the newer session (cubic P1, session
  // controller storage race).
  test('a restore write in flight cannot overwrite a later login', () async {
    final gate = Completer<void>();
    final auth = FakeAuthRepository()
      ..restoreResult = sampleSession(refreshToken: 'stale-restore')
      ..loginResult = sampleSession(refreshToken: 'fresh-login');
    final store = FakeSessionStore()
      ..serverUrl = 'http://127.0.0.1:8080'
      ..session = sampleSession();
    final container = _container(auth, store);
    final controller = container.read(sessionControllerProvider.notifier);

    store.writeSessionGate = gate;
    unawaited(controller.restore());
    // Wait until the restore's write is blocked inside the store, so login
    // starts while that write is in flight.
    while (store.writeAttempts == 0) {
      await Future<void>.delayed(Duration.zero);
    }

    final login = controller.login(
      serverUrl: 'http://127.0.0.1:8080',
      handle: 'alice',
      password: 'password123',
    );
    // Give login every chance to write. A correct store queues it behind the
    // blocked restore write; a direct write would land now.
    for (var i = 0; i < 20; i++) {
      await Future<void>.delayed(Duration.zero);
    }
    gate.complete();
    await login;
    for (var i = 0; i < 20; i++) {
      await Future<void>.delayed(Duration.zero);
    }

    expect(store.session?.refreshToken, 'fresh-login');
  });

  // Regression: a secure-store read failure during sign-out must not abort
  // local clearing (cubic P2, session controller logout).
  test('logout still clears storage when the store read throws', () async {
    final auth = FakeAuthRepository();
    final store = _ThrowingReadStore()
      ..serverUrl = 'http://127.0.0.1:8080'
      ..session = sampleSession();
    final container = _container(auth, store);

    await container.read(sessionControllerProvider.notifier).logout();

    expect(store.session, isNull);
    expect(
      container.read(sessionControllerProvider).status,
      SessionStatus.signedOut,
    );
  });

  // Regression: a secure-store read failure on restore must not sign out or
  // clear the stored session; it offers a retry that recovers once readable.
  test('restore shows restoreFailed and keeps the session when the store read throws', () async {
    final auth = FakeAuthRepository();
    final store = _ThrowingReadStore()
      ..serverUrl = 'http://127.0.0.1:8080'
      ..session = sampleSession();
    final container = _container(auth, store);
    final controller = container.read(sessionControllerProvider.notifier);

    await controller.restore();

    final failed = container.read(sessionControllerProvider);
    expect(failed.status, SessionStatus.restoreFailed);
    expect(failed.failure?.code, RelayErrorCode.storage);
    expect(failed.serverConfigured, isTrue);
    expect(store.session, isNotNull);
    expect(store.clearCalls, 0);
    expect(auth.restoreCalls, 0);

    store.throwOnRead = false;
    await controller.restore();

    final recovered = container.read(sessionControllerProvider);
    expect(recovered.status, SessionStatus.signedIn);
    expect(recovered.identity?.userId, 'user-1');
    expect(auth.restoreCalls, 1);
  });

  // Regression: a failed startup address read must surface as a retryable
  // storage failure on restore, start no engine, send no session, and recover
  // on retry on the saved server once storage is readable again.
  test('startup address read failure surfaces on restore and retry signs in on the saved server', () async {
    const saved = 'http://192.168.1.10:8080';
    final bridge = FakeEngineBridge();
    final store = _FailingStartupReadStore()
      ..failReads = true
      ..serverUrl = saved
      ..session = sampleSession(serverUrl: saved);
    final engine = EngineService(
      bridge: bridge,
      sessionStore: store,
      platform: 'android',
    );
    addTearDown(engine.dispose);
    await engine.ensureStarted();

    expect(engine.currentServerUrl, isNull);
    expect(bridge.startedUrls, isEmpty);
    expect(bridge.calls, ['init']);

    final auth = FakeAuthRepository();
    final container = _container(auth, store, engine: engine);
    final controller = container.read(sessionControllerProvider.notifier);

    await controller.restore();

    final failed = container.read(sessionControllerProvider);
    expect(failed.status, SessionStatus.restoreFailed);
    expect(failed.failure?.code, RelayErrorCode.storage);
    expect(auth.restoreCalls, 0);
    expect(bridge.startedUrls, isEmpty);
    expect(store.session, isNotNull);
    expect(store.clearCalls, 0);

    store.failReads = false;
    await controller.restore();

    final restored = container.read(sessionControllerProvider);
    expect(restored.status, SessionStatus.signedIn);
    expect(restored.identity?.serverUrl, saved);
    expect(auth.restoreCalls, 1);
    expect(bridge.startedUrls, [saved]);
    expect(engine.currentServerUrl, saved);
  });

  test(
    'sign out works from startup address read failure while reads fail',
    () async {
      final bridge = FakeEngineBridge();
      final store = _FailingStartupReadStore()
        ..failReads = true
        ..serverUrl = 'http://127.0.0.1:8080'
        ..session = sampleSession();
      final engine = EngineService(
        bridge: bridge,
        sessionStore: store,
        platform: 'android',
      );
      addTearDown(engine.dispose);
      await engine.ensureStarted();

      final auth = FakeAuthRepository();
      final container = _container(auth, store, engine: engine);
      final controller = container.read(sessionControllerProvider.notifier);
      await controller.restore();
      expect(
        container.read(sessionControllerProvider).status,
        SessionStatus.restoreFailed,
      );

      await controller.logout();

      final signedOut = container.read(sessionControllerProvider);
      expect(signedOut.status, SessionStatus.signedOut);
      expect(store.session, isNull);
      expect(auth.logoutCalls, 0);
      expect(bridge.startedUrls, isEmpty);
    },
  );

  test('address-only startup read failure without a session reaches restore and retry opens Welcome on the saved server', () async {
    const saved = 'http://192.168.1.10:8080';
    final bridge = FakeEngineBridge();
    final store = _ThrowingUrlReadStore()
      ..throwOnReadUrl = true
      ..serverUrl = saved;
    final engine = EngineService(
      bridge: bridge,
      sessionStore: store,
      platform: 'android',
    );
    addTearDown(engine.dispose);
    await engine.ensureStarted();
    expect(engine.currentServerUrl, isNull);
    expect(bridge.startedUrls, isEmpty);

    final auth = FakeAuthRepository();
    final container = _container(auth, store, engine: engine);
    final controller = container.read(sessionControllerProvider.notifier);

    await controller.restore();

    final failed = container.read(sessionControllerProvider);
    expect(failed.status, SessionStatus.restoreFailed);
    expect(failed.failure?.code, RelayErrorCode.storage);
    expect(auth.restoreCalls, 0);
    expect(auth.loginCalls, 0);
    expect(auth.registerCalls, 0);
    expect(bridge.startedUrls, isEmpty);

    store.throwOnReadUrl = false;
    await controller.restore();

    final next = container.read(sessionControllerProvider);
    expect(next.status, SessionStatus.signedOut);
    expect(next.serverConfigured, isTrue);
    expect(engine.currentServerUrl, saved);
    expect(bridge.startedUrls, [saved]);

    final serverUrl = await controller.savedServerUrl();
    expect(serverUrl, saved);
    final ok = await controller.login(
      serverUrl: serverUrl,
      handle: 'alice',
      password: 'password123',
    );
    expect(ok, isTrue);
    expect(auth.loginCalls, 1);
    expect(auth.lastServerUrl, saved);
  });

  for (final failure in [
    RelayErrorCode.internal,
    RelayErrorCode.unauthorized,
  ]) {
    test(
      'address recovery retries an engine start failure: $failure',
      () async {
        const saved = 'http://192.168.1.10:8080';
        final bridge = _FailingStartBridge();
        final store = _ThrowingUrlReadStore()
          ..throwOnReadUrl = true
          ..serverUrl = saved;
        final engine = EngineService(
          bridge: bridge,
          sessionStore: store,
          platform: 'android',
        );
        addTearDown(engine.dispose);
        await engine.ensureStarted();
        final auth = FakeAuthRepository();
        final container = _container(auth, store, engine: engine);
        final controller = container.read(sessionControllerProvider.notifier);
        await controller.restore();
        expect(
          container.read(sessionControllerProvider).status,
          SessionStatus.restoreFailed,
        );

        store.throwOnReadUrl = false;
        bridge.failure = RelayFailure(failure);
        await controller.restore();
        expect(
          container.read(sessionControllerProvider).status,
          SessionStatus.restoreFailed,
        );
        expect(
          container.read(sessionControllerProvider).failure?.code,
          failure,
        );
        expect(engine.serverUrlReadFailed, isTrue);
        expect(store.clearCalls, 0);

        bridge.failure = null;
        await controller.restore();
        expect(
          container.read(sessionControllerProvider).status,
          SessionStatus.signedOut,
        );
        expect(
          container.read(sessionControllerProvider).serverConfigured,
          isTrue,
        );
        expect(engine.serverUrlReadFailed, isFalse);
        expect(bridge.startedUrls, [saved]);
        expect(store.clearCalls, 0);
        expect(auth.restoreCalls, 0);
      },
    );
  }

  test(
    'address recovery retries a failed address write and listens for rotation',
    () async {
      const saved = 'http://192.168.1.10:8080';
      final bridge = FakeEngineBridge();
      final store = _ThrowingUrlReadStore()
        ..throwOnReadUrl = true
        ..serverUrl = saved;
      final engine = EngineService(
        bridge: bridge,
        sessionStore: store,
        platform: 'android',
      );
      addTearDown(engine.dispose);
      await engine.ensureStarted();
      final container = _container(FakeAuthRepository(), store, engine: engine);
      final controller = container.read(sessionControllerProvider.notifier);
      await controller.restore();

      store
        ..throwOnReadUrl = false
        ..throwOnWriteUrl = true;
      await controller.restore();
      expect(
        container.read(sessionControllerProvider).status,
        SessionStatus.restoreFailed,
      );
      expect(
        container.read(sessionControllerProvider).failure?.code,
        RelayErrorCode.internal,
      );
      expect(engine.serverUrlReadFailed, isTrue);
      expect(store.clearCalls, 0);

      store.throwOnWriteUrl = false;
      await controller.restore();
      expect(
        container.read(sessionControllerProvider).status,
        SessionStatus.signedOut,
      );
      expect(engine.serverUrlReadFailed, isFalse);
      expect(bridge.startedUrls, [saved]);
      bridge.emit(EngineSessionEvent.rotated(sampleSession(serverUrl: saved)));
      await Future<void>.delayed(Duration.zero);
      await engine.flushEvents();
      expect(store.session?.serverUrl, saved);
      expect(store.writeCalls, 1);
    },
  );

  test(
    'invalid saved address after a read failure asks for a server',
    () async {
      const saved = 'bad-url';
      final bridge = FakeEngineBridge()..invalidUrls.add(saved);
      final store = _ThrowingUrlReadStore()
        ..throwOnReadUrl = true
        ..serverUrl = saved;
      final engine = EngineService(
        bridge: bridge,
        sessionStore: store,
        platform: 'android',
      );
      addTearDown(engine.dispose);
      await engine.ensureStarted();
      final container = _container(FakeAuthRepository(), store, engine: engine);
      final controller = container.read(sessionControllerProvider.notifier);
      await controller.restore();
      store.throwOnReadUrl = false;
      await controller.restore();
      final state = container.read(sessionControllerProvider);
      expect(state.status, SessionStatus.signedOut);
      expect(state.serverConfigured, isFalse);
      expect(state.failure, isNull);
      expect(store.clearCalls, 0);
      expect(store.serverUrl, saved);
      expect(engine.serverUrlReadFailed, isTrue);
      expect(bridge.startedUrls, isEmpty);

      store.serverUrl = 'http://127.0.0.1:8080';
      await controller.restore();
      expect(
        container.read(sessionControllerProvider).status,
        SessionStatus.signedOut,
      );
      expect(
        container.read(sessionControllerProvider).serverConfigured,
        isTrue,
      );
      expect(engine.serverUrlReadFailed, isFalse);
      expect(bridge.startedUrls, [store.serverUrl]);
      expect(store.clearCalls, 0);
    },
  );

  test(
    'a recovery read with no saved address clears the read failure',
    () async {
      debugDefaultServerUrlOverride = '';
      addTearDown(() => debugDefaultServerUrlOverride = null);
      final store = _ThrowingUrlReadStore()..throwOnReadUrl = true;
      final engine = EngineService(
        bridge: FakeEngineBridge(),
        sessionStore: store,
        platform: 'android',
      );
      addTearDown(engine.dispose);
      await engine.ensureStarted();
      final container = _container(FakeAuthRepository(), store, engine: engine);
      final controller = container.read(sessionControllerProvider.notifier);
      await controller.restore();
      store.throwOnReadUrl = false;
      await controller.restore();
      expect(engine.serverUrlReadFailed, isFalse);
      expect(
        container.read(sessionControllerProvider).status,
        SessionStatus.signedOut,
      );
      expect(
        container.read(sessionControllerProvider).serverConfigured,
        isFalse,
      );
    },
  );

  test(
    'sign out works from an address-only startup read failure while reads fail',
    () async {
      const saved = 'http://192.168.1.10:8080';
      final bridge = FakeEngineBridge();
      final store = _ThrowingUrlReadStore()
        ..throwOnReadUrl = true
        ..serverUrl = saved;
      final engine = EngineService(
        bridge: bridge,
        sessionStore: store,
        platform: 'android',
      );
      addTearDown(engine.dispose);
      await engine.ensureStarted();

      final auth = FakeAuthRepository();
      final container = _container(auth, store, engine: engine);
      final controller = container.read(sessionControllerProvider.notifier);
      await controller.restore();
      expect(
        container.read(sessionControllerProvider).status,
        SessionStatus.restoreFailed,
      );

      await controller.logout();

      final signedOut = container.read(sessionControllerProvider);
      expect(signedOut.status, SessionStatus.signedOut);
      expect(store.session, isNull);
      expect(auth.logoutCalls, 0);
      expect(bridge.startedUrls, isEmpty);
    },
  );

  test(
    'sign out after a recovery whose address write failed keeps the server',
    () async {
      const saved = 'http://192.168.1.10:8080';
      final store = _ThrowingUrlReadStore()
        ..throwOnReadUrl = true
        ..serverUrl = saved
        ..session = sampleSession(serverUrl: saved);
      final engine = EngineService(
        bridge: FakeEngineBridge(),
        sessionStore: store,
        platform: 'android',
      );
      addTearDown(engine.dispose);
      await engine.ensureStarted();
      final container = _container(FakeAuthRepository(), store, engine: engine);
      final controller = container.read(sessionControllerProvider.notifier);
      await controller.restore();
      store
        ..throwOnReadUrl = false
        ..throwOnWriteUrl = true;
      await controller.restore();
      expect(
        container.read(sessionControllerProvider).status,
        SessionStatus.restoreFailed,
      );

      await controller.logout();

      final signedOut = container.read(sessionControllerProvider);
      expect(signedOut.status, SessionStatus.signedOut);
      expect(signedOut.serverConfigured, isTrue);
      expect(store.session, isNull);
    },
  );

  test('sign out with no stored session leaves the engine alone', () async {
    final bridge = FakeEngineBridge();
    final store = FakeSessionStore()..serverUrl = 'http://127.0.0.1:8080';
    final engine = EngineService(
      bridge: bridge,
      sessionStore: store,
      platform: 'android',
    );
    addTearDown(engine.dispose);
    await engine.ensureStarted();
    final auth = FakeAuthRepository()
      ..engineIdentity = sampleSession().identity;
    final container = _container(auth, store, engine: engine);

    await container.read(sessionControllerProvider.notifier).logout();

    expect(bridge.calls, isNot(contains('shutdown')));
    expect(auth.logoutCalls, 0);
  });

  test('address-only startup read failure with a stored session recovers on the saved server', () async {
    const saved = 'http://192.168.1.10:8080';
    final bridge = FakeEngineBridge();
    final store = _ThrowingUrlReadStore()
      ..throwOnReadUrl = true
      ..serverUrl = saved
      ..session = sampleSession(serverUrl: saved);
    final engine = EngineService(
      bridge: bridge,
      sessionStore: store,
      platform: 'android',
    );
    addTearDown(engine.dispose);
    await engine.ensureStarted();
    expect(engine.currentServerUrl, isNull);

    final auth = FakeAuthRepository();
    final container = _container(auth, store, engine: engine);
    final controller = container.read(sessionControllerProvider.notifier);

    await controller.restore();

    final failed = container.read(sessionControllerProvider);
    expect(failed.status, SessionStatus.restoreFailed);
    expect(failed.failure?.code, RelayErrorCode.storage);
    expect(auth.restoreCalls, 0);
    expect(store.session, isNotNull);
    expect(bridge.startedUrls, isEmpty);

    store.throwOnReadUrl = false;
    await controller.restore();

    final restored = container.read(sessionControllerProvider);
    expect(restored.status, SessionStatus.signedIn);
    expect(restored.identity?.serverUrl, saved);
    expect(auth.restoreCalls, 1);
    expect(bridge.startedUrls, [saved]);
    expect(engine.currentServerUrl, saved);
  });

  // Regression: storage write failures must propagate out of _enqueueStorage so
  // login/restore/saveServerUrl never report success without persisting, and
  // the queue stays usable afterwards (cubic P1, agy6 #1).
  test('login does not sign in when persisting the session throws', () async {
    final auth = FakeAuthRepository();
    final store = _ThrowingWriteStore()..throwOnWriteSession = true;
    final container = _container(auth, store);
    final controller = container.read(sessionControllerProvider.notifier);

    final ok = await controller.login(
      serverUrl: 'http://127.0.0.1:8080',
      handle: 'alice',
      password: 'password123',
    );

    expect(ok, isFalse);
    final failedState = container.read(sessionControllerProvider);
    expect(failedState.status, SessionStatus.signedOut);
    expect(failedState.identity, isNull);
    expect(failedState.failure?.code, RelayErrorCode.internal);
    expect(store.session, isNull);

    // Subsequent queued writes still run after a failed write.
    store.throwOnWriteSession = false;
    final retryOk = await controller.login(
      serverUrl: 'http://127.0.0.1:8080',
      handle: 'alice',
      password: 'password123',
    );
    expect(retryOk, isTrue);
    expect(
      container.read(sessionControllerProvider).status,
      SessionStatus.signedIn,
    );
    expect(store.session, isNotNull);
  });

  test('saveServerUrl propagates storage write errors', () async {
    final auth = FakeAuthRepository();
    final store = _ThrowingWriteStore()..throwOnWriteUrl = true;
    final container = _container(auth, store);

    await expectLater(
      container
          .read(sessionControllerProvider.notifier)
          .saveServerUrl('http://10.0.2.2:8080'),
      throwsA(isA<StateError>()),
    );
    expect(store.serverUrl, isNull);
  });

  test(
    'restore sets restoreFailed when persisting the rotated session throws',
    () async {
      final auth = FakeAuthRepository()
        ..restoreResult = sampleSession(refreshToken: 'rotated-token');
      final store = _ThrowingWriteStore()
        ..serverUrl = 'http://127.0.0.1:8080'
        ..session = sampleSession()
        ..throwOnWriteSession = true;
      final container = _container(auth, store);

      await container.read(sessionControllerProvider.notifier).restore();

      final state = container.read(sessionControllerProvider);
      expect(state.status, SessionStatus.restoreFailed);
      expect(state.failure?.code, RelayErrorCode.internal);
      expect(state.serverConfigured, isTrue);
    },
  );

  // Regression: when reading the saved server URL throws during logout, skip
  // the remote revoke instead of falling back to the default URL, clear local
  // session state and tokens, and log only the error type (cubic P1, SEC-001).
  test(
    'logout skips remote revoke and logs error type when saved URL read throws',
    () async {
      final logs = <String>[];
      final previousDebugPrint = debugPrint;
      debugPrint = (String? message, {int? wrapWidth}) {
        if (message != null) logs.add(message);
      };
      addTearDown(() => debugPrint = previousDebugPrint);

      final auth = FakeAuthRepository()
        ..loginResult = sampleSession(
          refreshToken: 'secret-refresh-token',
          serverUrl: 'https://custom.example.com',
        );
      final store = _ThrowingUrlReadStore();
      final container = _container(auth, store);
      final controller = container.read(sessionControllerProvider.notifier);

      await controller.login(
        serverUrl: 'https://custom.example.com',
        handle: 'alice',
        password: 'password123',
      );
      store.throwOnReadUrl = true;

      await controller.logout();

      expect(auth.logoutCalls, 0);
      expect(store.session, isNull);
      expect(store.clearCalls, greaterThan(0));
      final state = container.read(sessionControllerProvider);
      expect(state.status, SessionStatus.signedOut);
      expect(state.identity, isNull);
      expect(logs.any((line) => line.contains('StateError')), isTrue);
      for (final line in logs) {
        expect(line, isNot(contains('custom.example.com')));
        expect(line, isNot(contains('secret-url-in-exception')));
        expect(line, isNot(contains('secret-refresh-token')));
      }
    },
  );

  // Regression (cubic, agy6 #2): transient restoreFailed must keep
  // serverConfigured as it was before the failure so logout returns to
  // Welcome with the configured server intact.
  test(
    'restoreFailed keeps serverConfigured through transient failure and logout',
    () async {
      final auth = FakeAuthRepository()
        ..failures['restore'] = failure(RelayErrorCode.network);
      final store = FakeSessionStore()
        ..serverUrl = 'http://127.0.0.1:8080'
        ..session = sampleSession();
      final container = _container(auth, store);
      final controller = container.read(sessionControllerProvider.notifier);

      expect(
        container.read(sessionControllerProvider).serverConfigured,
        isTrue,
      );

      await controller.restore();
      final failed = container.read(sessionControllerProvider);
      expect(failed.status, SessionStatus.restoreFailed);
      expect(failed.serverConfigured, isTrue);

      await controller.logout();
      final signedOut = container.read(sessionControllerProvider);
      expect(signedOut.status, SessionStatus.signedOut);
      expect(signedOut.serverConfigured, isTrue);
    },
  );

  test(
    'logout sets credentialsNotCleared when clearing storage throws (F8)',
    () async {
      final auth = FakeAuthRepository();
      final store = _ThrowingClearStore()
        ..serverUrl = 'http://127.0.0.1:8080'
        ..session = sampleSession();
      final container = _container(auth, store);
      final controller = container.read(sessionControllerProvider.notifier);

      store.throwOnClear = true;
      await controller.logout();

      final failedClear = container.read(sessionControllerProvider);
      expect(failedClear.status, SessionStatus.signedOut);
      expect(failedClear.credentialsNotCleared, isTrue);

      auth.failures['login'] = const RelayFailure(RelayErrorCode.unauthorized);
      expect(
        await controller.login(
          serverUrl: 'http://127.0.0.1:8080',
          handle: 'alice',
          password: 'password123',
        ),
        isFalse,
      );
      expect(
        container.read(sessionControllerProvider).credentialsNotCleared,
        isTrue,
      );

      store.throwOnClear = false;
      await controller.logout();
      expect(
        container.read(sessionControllerProvider).credentialsNotCleared,
        isFalse,
      );
    },
  );

  test('login and restore observe credentialsUnsaved and credentialsNotCleared when engine persistence fails (4957842739)', () async {
    final bridge = FakeEngineBridge();
    final store = FailingSessionStore()
      ..serverUrl = 'http://127.0.0.1:8080'
      ..session = sampleSession(refreshToken: 'stale-token')
      ..failWrites = true
      ..failClears = true;
    final engine = EngineService(
      bridge: bridge,
      sessionStore: store,
      platform: 'android',
      retryDelay: (_) async {},
    );
    addTearDown(engine.dispose);
    await engine.ensureStarted();

    final auth = FakeAuthRepository()
      ..loginResult = sampleSession(refreshToken: 'login-newest')
      ..restoreResult = sampleSession(refreshToken: 'restore-newest');
    final container = _container(auth, store, engine: engine);
    final controller = container.read(sessionControllerProvider.notifier);

    expect(
      await controller.login(
        serverUrl: 'http://127.0.0.1:8080',
        handle: 'alice',
        password: 'password123',
      ),
      isTrue,
    );
    final afterLogin = container.read(sessionControllerProvider);
    expect(afterLogin.status, SessionStatus.signedIn);
    expect(afterLogin.credentialsUnsaved, isTrue);
    expect(afterLogin.credentialsNotCleared, isTrue);
    expect(store.session?.refreshToken, 'stale-token');

    // Recovery on retry clears both warnings and persists newest login token.
    store
      ..failWrites = false
      ..failClears = false;
    await engine.retryUnsavedCredentials();
    await Future<void>.delayed(Duration.zero);

    final recovered = container.read(sessionControllerProvider);
    expect(recovered.credentialsUnsaved, isFalse);
    expect(recovered.credentialsNotCleared, isFalse);
    expect(store.session?.refreshToken, 'login-newest');

    // Now fail writes (with cleanup allowed) during restore.
    store.failWrites = true;
    await controller.restore();
    final afterRestore = container.read(sessionControllerProvider);
    expect(afterRestore.status, SessionStatus.signedIn);
    expect(afterRestore.credentialsUnsaved, isTrue);
    expect(afterRestore.credentialsNotCleared, isFalse);
    expect(store.session, isNull);

    store.failWrites = false;
    await engine.retryUnsavedCredentials();
    await Future<void>.delayed(Duration.zero);
    expect(
      container.read(sessionControllerProvider).credentialsUnsaved,
      isFalse,
    );
    expect(store.session?.refreshToken, 'restore-newest');
  });

  test('failed login and failed restore preserve credentialsUnsaved until a subsequent write succeeds (4957842774)', () async {
    final bridge = FakeEngineBridge();
    final store = FailingSessionStore()
      ..serverUrl = 'http://127.0.0.1:8080'
      ..session = sampleSession(refreshToken: 'stored-token');
    final engine = EngineService(
      bridge: bridge,
      sessionStore: store,
      platform: 'android',
      retryDelay: (_) async {},
    );
    addTearDown(engine.dispose);
    await engine.ensureStarted();

    final auth = FakeAuthRepository();
    final container = _container(auth, store, engine: engine);
    final controller = container.read(sessionControllerProvider.notifier);

    expect(
      await controller.login(
        serverUrl: 'http://127.0.0.1:8080',
        handle: 'alice',
        password: 'password123',
      ),
      isTrue,
    );
    // Fail a rotation write while retaining storage so restore can run next.
    store
      ..failWrites = true
      ..failClears = true;
    bridge.emit(
      EngineSessionEvent.rotated(sampleSession(refreshToken: 'unsaved-token')),
    );
    await Future<void>.delayed(Duration.zero);
    await engine.flushEvents();
    await Future<void>.delayed(Duration.zero);
    expect(
      container.read(sessionControllerProvider).credentialsUnsaved,
      isTrue,
    );

    // Failed login (RelayFailure and unexpected error) preserves credentialsUnsaved.
    auth.failures['login'] = failure(RelayErrorCode.invalidCredentials);
    expect(
      await controller.login(
        serverUrl: 'http://127.0.0.1:8080',
        handle: 'alice',
        password: 'wrong',
      ),
      isFalse,
    );
    expect(
      container.read(sessionControllerProvider).credentialsUnsaved,
      isTrue,
    );

    // Failed restore (non-transient failure -> restoreFailed) preserves credentialsUnsaved.
    auth.failures['restore'] = failure(RelayErrorCode.invalidRequest);
    await controller.restore();
    expect(
      container.read(sessionControllerProvider).status,
      SessionStatus.restoreFailed,
    );
    expect(
      container.read(sessionControllerProvider).credentialsUnsaved,
      isTrue,
    );

    // Failed restore (network with no engine session -> restoreFailed) preserves credentialsUnsaved.
    auth.failures['restore'] = failure(RelayErrorCode.network);
    await controller.restore();
    expect(
      container.read(sessionControllerProvider).status,
      SessionStatus.restoreFailed,
    );
    expect(
      container.read(sessionControllerProvider).credentialsUnsaved,
      isTrue,
    );

    // Subsequent successful write clears the warning.
    store
      ..failWrites = false
      ..failClears = false;
    await engine.retryUnsavedCredentials();
    await Future<void>.delayed(Duration.zero);
    expect(
      container.read(sessionControllerProvider).credentialsUnsaved,
      isFalse,
    );
    expect(store.session?.refreshToken, 'unsaved-token');
  });

  test('failed restore preserves credentialsNotCleared until a subsequent delete or write succeeds (4957842774)', () async {
    final bridge = FakeEngineBridge();
    final store = FailingSessionStore()
      ..serverUrl = 'http://127.0.0.1:8080'
      ..session = sampleSession(refreshToken: 'stuck-token');
    final engine = EngineService(
      bridge: bridge,
      sessionStore: store,
      platform: 'android',
      retryDelay: (_) async {},
    );
    addTearDown(engine.dispose);
    await engine.ensureStarted();

    final auth = FakeAuthRepository();
    final container = _container(auth, store, engine: engine);
    final controller = container.read(sessionControllerProvider.notifier);

    store.failClears = true;
    await controller.logout();
    expect(
      container.read(sessionControllerProvider).credentialsNotCleared,
      isTrue,
    );

    // Non-transient restore failure must preserve credentialsNotCleared.
    auth.failures['restore'] = failure(RelayErrorCode.invalidRequest);
    await controller.restore();
    expect(
      container.read(sessionControllerProvider).status,
      SessionStatus.restoreFailed,
    );
    expect(
      container.read(sessionControllerProvider).credentialsNotCleared,
      isTrue,
    );

    // Rejected credentials whose storage clear also throws must preserve it.
    auth.failures['restore'] = failure(RelayErrorCode.unauthorized);
    await controller.restore();
    expect(
      container.read(sessionControllerProvider).status,
      SessionStatus.restoreFailed,
    );
    expect(
      container.read(sessionControllerProvider).credentialsNotCleared,
      isTrue,
    );

    // Subsequent successful delete clears the warning.
    store.failClears = false;
    await controller.logout();
    expect(
      container.read(sessionControllerProvider).credentialsNotCleared,
      isFalse,
    );
    expect(store.session, isNull);
  });

  test('logout combining remote revocation failure and storage delete failure stays signed out with credentialsNotCleared (4957842856)', () async {
    final bridge = FakeEngineBridge();
    final store = FailingSessionStore()..serverUrl = 'http://127.0.0.1:8080';
    final engine = EngineService(
      bridge: bridge,
      sessionStore: store,
      platform: 'android',
      retryDelay: (_) async {},
    );
    addTearDown(engine.dispose);
    await engine.ensureStarted();

    final auth = FakeAuthRepository()
      ..engineIdentity = sampleSession().identity;
    final container = _container(auth, store, engine: engine);
    final controller = container.read(sessionControllerProvider.notifier);

    await controller.login(
      serverUrl: 'http://127.0.0.1:8080',
      handle: 'alice',
      password: 'password123',
    );
    expect(
      container.read(sessionControllerProvider).status,
      SessionStatus.signedIn,
    );

    auth.failures['logout'] = failure(RelayErrorCode.network);
    store.failClears = true;
    await controller.logout();

    final state = container.read(sessionControllerProvider);
    expect(auth.logoutCalls, 1);
    expect(state.status, SessionStatus.signedOut);
    expect(state.identity, isNull);
    expect(state.credentialsNotCleared, isTrue);
    expect(store.session, isNotNull);
    expect(bridge.calls, contains('shutdown'));
  });

  testWidgets(
    'restore timeout preserves credentialsUnsaved and credentialsNotCleared (4957842774)',
    (tester) async {
      final bridge = FakeEngineBridge();
      final store = FailingSessionStore()
        ..serverUrl = 'http://127.0.0.1:8080'
        ..session = sampleSession(refreshToken: 'stuck-token');
      final engine = EngineService(
        bridge: bridge,
        sessionStore: store,
        platform: 'android',
        retryDelay: (_) async {},
      );
      addTearDown(engine.dispose);
      await engine.ensureStarted();
      await tester.pump();

      final auth = FakeAuthRepository();
      final container = _container(auth, store, engine: engine);
      final controller = container.read(sessionControllerProvider.notifier);

      expect(
        await controller.login(
          serverUrl: 'http://127.0.0.1:8080',
          handle: 'alice',
          password: 'password123',
        ),
        isTrue,
      );
      store
        ..failWrites = true
        ..failClears = true;
      bridge.emit(
        EngineSessionEvent.rotated(
          sampleSession(refreshToken: 'unsaved-token'),
        ),
      );
      await tester.pump();
      await engine.flushEvents();
      await tester.pump();
      expect(
        container.read(sessionControllerProvider).credentialsUnsaved,
        isTrue,
      );
      expect(
        container.read(sessionControllerProvider).credentialsNotCleared,
        isTrue,
      );

      final gate = Completer<void>();
      addTearDown(() {
        if (!gate.isCompleted) gate.complete();
      });
      auth.restoreGate = gate;
      unawaited(controller.restore());
      await tester.pump(SessionController.restoreTimeout);

      final timedOut = container.read(sessionControllerProvider);
      expect(timedOut.status, SessionStatus.restoreFailed);
      expect(timedOut.failure?.code, RelayErrorCode.network);
      expect(timedOut.credentialsUnsaved, isTrue);
      expect(timedOut.credentialsNotCleared, isTrue);
    },
  );
}

void _earlyClearTests() {
  const url = 'http://127.0.0.1:8080';

  testWidgets('second sign-out still clears before the engine stops', (
    tester,
  ) async {
    final store = _NoticeStore()
      ..session = sampleSession()
      ..serverUrl = url;
    final engine = _ObservedEndEngine(store);
    addTearDown(engine.dispose);
    final auth = FakeAuthRepository()
      ..engineIdentity = sampleSession().identity
      ..engineSignOutGate = Completer<void>()
      ..failures['logout'] = failure(RelayErrorCode.network);
    final container = _container(auth, store, engine: engine);
    final controller = container.read(sessionControllerProvider.notifier);
    unawaited(controller.logout());
    await tester.pump();
    expect(auth.engineSignOutCalls, 1);
    unawaited(controller.logout());
    await tester.pump();
    await tester.pump(SessionController.engineSignOutLimit);
    expect(engine.ends, 1);
    expect(engine.sessionAtEnd, isNull);
    auth.engineSignOutGate!.complete();
    await tester.pump();
  });

  for (final mode in ['success', 'hang', 'fail', 'rotation', 'normal']) {
    testWidgets('sign-out $mode clears credentials around engine stop', (
      tester,
    ) async {
      final store = _NoticeStore()
        ..session = sampleSession()
        ..serverUrl = url;
      final engine = _ObservedEndEngine(store);
      addTearDown(engine.dispose);
      final auth = FakeAuthRepository()
        ..engineIdentity = sampleSession().identity;
      if (mode != 'normal') {
        auth.failures['logout'] = failure(RelayErrorCode.network);
      }
      if (mode == 'rotation') {
        engine.onEnd = () async {
          await store.writeSession(sampleSession(refreshToken: 'rotated'));
        };
      }
      final container = _container(auth, store, engine: engine);
      final controller = container.read(sessionControllerProvider.notifier);
      final gate = mode == 'hang' || mode == 'fail'
          ? (store.clearGate = Completer<void>())
          : null;
      unawaited(controller.logout());
      await tester.pump();
      if (mode == 'hang') {
        expect(engine.ends, 0);
        await tester.pump(SessionController.restoreTimeout);
        expect(engine.ends, 1);
        expect(
          container.read(sessionControllerProvider).status,
          SessionStatus.signedOut,
        );
        gate!.complete();
      } else if (mode == 'fail') {
        gate!.completeError(StateError('clear failed'));
      }
      await tester.pump();
      expect(engine.ends, mode == 'normal' ? 0 : 1);
      if (mode == 'success' || mode == 'rotation') {
        expect(engine.sessionAtEnd, isNull);
      }
      expect(store.session, isNull);
      expect(store.clearCalls, mode == 'normal' || mode == 'fail' ? 1 : 2);
      expect(
        container.read(sessionControllerProvider).status,
        SessionStatus.signedOut,
      );
    });
  }

  testWidgets('superseded queued early clear cannot remove a newer login', (
    tester,
  ) async {
    final store = _NoticeStore()
      ..session = sampleSession()
      ..serverUrl = url;
    final engine = _ObservedEndEngine(store);
    addTearDown(engine.dispose);
    final auth = FakeAuthRepository()
      ..engineIdentity = sampleSession().identity
      ..loginResult = sampleSession(refreshToken: 'new');
    auth.failures['logout'] = failure(RelayErrorCode.network);
    final container = _container(auth, store, engine: engine);
    final controller = container.read(sessionControllerProvider.notifier);
    final gate = Completer<void>();
    unawaited(engine.coordinateSession(() => gate.future));
    unawaited(controller.logout());
    await tester.pump();
    final login = controller.login(
      serverUrl: url,
      handle: 'new',
      password: 'password',
    );
    await tester.pump(SessionController.restoreTimeout);
    expect(engine.ends, 1);
    gate.complete();
    await tester.pump();
    expect(await login, isTrue);
    expect(store.session?.refreshToken, 'new');
    expect(store.clearCalls, 0);
  });
}

void _clearNoticeTests() {
  const url = 'http://127.0.0.1:8080';
  const limit = SessionController.clearNoticeLimit;

  testWidgets('late clear removes notice during a failed newer login', (
    tester,
  ) async {
    final auth = FakeAuthRepository();
    final store = _NoticeStore()
      ..session = sampleSession()
      ..serverUrl = url;
    final container = _container(auth, store);
    final controller = container.read(sessionControllerProvider.notifier);
    final clear = store.clearGate = Completer<void>();
    unawaited(controller.logout());
    await tester.pump();
    await tester.pump(limit);
    expect(
      container.read(sessionControllerProvider).credentialsNotCleared,
      isTrue,
    );
    auth.loginGate = Completer<void>();
    auth.failures['login'] = failure(RelayErrorCode.invalidCredentials);
    final login = controller.login(
      serverUrl: url,
      handle: 'new',
      password: 'wrong',
    );
    await tester.pump();
    clear.complete();
    await tester.pump();
    expect(store.session, isNull);
    expect(
      container.read(sessionControllerProvider).credentialsNotCleared,
      isFalse,
    );
    auth.loginGate!.complete();
    await tester.pump();
    expect(await login, isFalse);
    expect(
      container.read(sessionControllerProvider).credentialsNotCleared,
      isFalse,
    );
  });

  testWidgets('dispose cancels a pending clear notice timer', (tester) async {
    final store = _NoticeStore()
      ..session = sampleSession()
      ..serverUrl = url;
    final container = _container(FakeAuthRepository(), store);
    store.clearGate = Completer<void>();
    unawaited(container.read(sessionControllerProvider.notifier).logout());
    await tester.pump();
    container.dispose();
  });

  testWidgets('failed owed clear reports notice during restore failure', (
    tester,
  ) async {
    final auth = FakeAuthRepository()
      ..failures['restore'] = failure(RelayErrorCode.network);
    final store = _NoticeStore()
      ..session = sampleSession()
      ..serverUrl = url;
    final container = _container(auth, store);
    final controller = container.read(sessionControllerProvider.notifier);
    await controller.restore();
    expect(
      container.read(sessionControllerProvider).status,
      SessionStatus.restoreFailed,
    );
    auth.logoutGate = Completer<void>();
    unawaited(controller.logout());
    await tester.pump();
    auth.loginGate = Completer<void>();
    final login = controller.login(
      serverUrl: url,
      handle: 'new',
      password: 'password',
    );
    await tester.pump();
    final clear = store.clearGate = Completer<void>();
    var noticedWhileRestoreFailed = false;
    container.listen(sessionControllerProvider, (previous, next) {
      if (next.status == SessionStatus.restoreFailed &&
          next.credentialsNotCleared) {
        noticedWhileRestoreFailed = true;
      }
    });
    final restore = controller.restore();
    await tester.pump();
    clear.completeError(StateError('clear failed'));
    await tester.pump();
    await restore;
    expect(noticedWhileRestoreFailed, isTrue);
    auth.logoutGate!.complete();
    auth.loginGate!.complete();
    await tester.pump();
    expect(await login, isFalse);
  });

  for (final fails in [false, true]) {
    testWidgets('slow sign-out clear ${fails ? 'fails' : 'succeeds'}', (
      tester,
    ) async {
      final store = _NoticeStore()
        ..session = sampleSession()
        ..serverUrl = url;
      final container = _container(FakeAuthRepository(), store);
      final controller = container.read(sessionControllerProvider.notifier);
      final gate = store.clearGate = Completer<void>();
      var finished = false;
      unawaited(controller.logout().then((_) => finished = true));
      await tester.pump();
      expect(
        container.read(sessionControllerProvider).status,
        SessionStatus.signedOut,
      );
      expect(
        container.read(sessionControllerProvider).credentialsNotCleared,
        isFalse,
      );
      await tester.pump(limit - const Duration(milliseconds: 1));
      expect(
        container.read(sessionControllerProvider).credentialsNotCleared,
        isFalse,
      );
      expect(finished, isFalse);
      await tester.pump(const Duration(milliseconds: 1));
      expect(
        container.read(sessionControllerProvider).credentialsNotCleared,
        isTrue,
      );
      expect(finished, isFalse);
      if (fails) {
        gate.completeError(StateError('clear failed'));
      } else {
        gate.complete();
      }
      await tester.pump();
      expect(finished, isTrue);
      expect(
        container.read(sessionControllerProvider).credentialsNotCleared,
        fails,
      );
      expect(store.session == null, !fails);
    });
  }

  testWidgets('clear just before the limit never shows a notice', (
    tester,
  ) async {
    final store = _NoticeStore()
      ..session = sampleSession()
      ..serverUrl = url;
    final container = _container(FakeAuthRepository(), store);
    final gate = store.clearGate = Completer<void>();
    unawaited(container.read(sessionControllerProvider.notifier).logout());
    await tester.pump();
    await tester.pump(limit - const Duration(milliseconds: 1));
    gate.complete();
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 1));
    expect(
      container.read(sessionControllerProvider).credentialsNotCleared,
      isFalse,
    );
    expect(store.session, isNull);
  });

  testWidgets('old clear cannot change a newer sign-in', (tester) async {
    final store = _NoticeStore()
      ..session = sampleSession()
      ..serverUrl = url;
    final container = _container(FakeAuthRepository(), store);
    final controller = container.read(sessionControllerProvider.notifier);
    final gate = store.clearGate = Completer<void>();
    unawaited(controller.logout());
    await tester.pump();
    final login = controller.login(
      serverUrl: url,
      handle: 'new',
      password: 'password',
    );
    await tester.pump(limit);
    expect(container.read(sessionControllerProvider).busy, isTrue);
    expect(
      container.read(sessionControllerProvider).credentialsNotCleared,
      isFalse,
    );
    gate.complete();
    await tester.pump();
    expect(await login, isTrue);
    expect(
      container.read(sessionControllerProvider).status,
      SessionStatus.signedIn,
    );
    expect(
      container.read(sessionControllerProvider).credentialsNotCleared,
      isFalse,
    );
  });

  testWidgets('owed clear after failed login warns while hanging', (
    tester,
  ) async {
    final auth = FakeAuthRepository();
    final store = _NoticeStore()
      ..session = sampleSession()
      ..serverUrl = url;
    final container = _container(auth, store);
    final controller = container.read(sessionControllerProvider.notifier);
    final first = store.clearGate = Completer<void>();
    unawaited(controller.logout());
    await tester.pump();
    auth.failures['login'] = failure(RelayErrorCode.invalidCredentials);
    final owed = store.clearGate = Completer<void>();
    expect(
      await controller.login(serverUrl: url, handle: 'new', password: 'wrong'),
      isFalse,
    );
    first.completeError(StateError('first clear failed'));
    await tester.pump();
    await tester.pump(limit);
    expect(
      container.read(sessionControllerProvider).credentialsNotCleared,
      isTrue,
    );
    owed.complete();
    await tester.pump();
    expect(
      container.read(sessionControllerProvider).credentialsNotCleared,
      isFalse,
    );
    expect(store.session, isNull);
  });

  for (final owed in [false, true]) {
    testWidgets(
      'dispose during ${owed ? 'owed clear failure' : 'hanging clear'}',
      (tester) async {
        final auth = FakeAuthRepository();
        final store = _NoticeStore()
          ..session = sampleSession()
          ..serverUrl = url;
        final container = _container(auth, store);
        final controller = container.read(sessionControllerProvider.notifier);
        final first = store.clearGate = Completer<void>();
        unawaited(controller.logout());
        await tester.pump();
        var pending = first;
        if (owed) {
          auth.failures['login'] = failure(RelayErrorCode.invalidCredentials);
          pending = store.clearGate = Completer<void>();
          expect(
            await controller.login(
              serverUrl: url,
              handle: 'new',
              password: 'wrong',
            ),
            isFalse,
          );
          first.completeError(StateError('first clear failed'));
          await tester.pump();
        }
        container.dispose();
        await tester.pump(limit);
        if (owed) {
          pending.completeError(StateError('clear failed'));
        } else {
          pending.complete();
        }
        await tester.pump();
        expect(tester.takeException(), isNull);
      },
    );
  }

  testWidgets('a stuck preceding write starts the clear notice clock', (
    tester,
  ) async {
    final store = _NoticeStore()
      ..session = sampleSession()
      ..serverUrl = url;
    final container = _container(FakeAuthRepository(), store);
    final controller = container.read(sessionControllerProvider.notifier);
    final write = store.writeSessionGate = Completer<void>();
    final login = controller.login(
      serverUrl: url,
      handle: 'first',
      password: 'password',
    );
    await tester.pump();
    expect(store.writeAttempts, 1);
    unawaited(controller.logout());
    await tester.pump();
    expect(
      container.read(sessionControllerProvider).status,
      SessionStatus.signedOut,
    );
    await tester.pump(limit);
    expect(
      container.read(sessionControllerProvider).credentialsNotCleared,
      isTrue,
    );
    expect(store.clearCalls, 0);
    write.complete();
    await tester.pump();
    expect(await login, isFalse);
    expect(store.session, isNull);
    expect(
      container.read(sessionControllerProvider).credentialsNotCleared,
      isFalse,
    );
  });
}

class _ObservedEndEngine extends EngineService {
  _ObservedEndEngine(this.store)
    : super(
        bridge: FakeEngineBridge(),
        sessionStore: store,
        platform: 'android',
      );

  final FakeSessionStore store;
  int ends = 0;
  StoredSession? sessionAtEnd;
  Future<void> Function()? onEnd;

  @override
  Future<void> endLocalSession() async {
    ends += 1;
    sessionAtEnd = store.session;
    await onEnd?.call();
  }
}

class _NoticeStore extends FakeSessionStore {
  Completer<void>? clearGate;

  @override
  Future<void> clearSession() async {
    final gate = clearGate;
    clearGate = null;
    await gate?.future;
    await super.clearSession();
  }
}

/// Reports the session the engine held, then lets the engine sign it out
/// before the caller can act on the answer.
class _SignOutAfterWhoami extends FakeAuthRepository {
  _SignOutAfterWhoami(this._signOut);

  final Future<void> Function() _signOut;

  @override
  Future<SessionIdentity?> signedInIdentity() async {
    final held = engineIdentity;
    engineIdentity = null;
    await _signOut();
    return held;
  }
}

/// A store whose session deletes fail while [throwOnClear] is set.
class _ThrowingClearStore extends FakeSessionStore {
  bool throwOnClear = false;

  @override
  Future<void> clearSession() async {
    if (throwOnClear) throw StateError('keystore delete failed');
    await super.clearSession();
  }
}

/// A store whose session read fails, as a locked keychain can.
class _ThrowingReadStore extends FakeSessionStore {
  bool throwOnRead = true;

  @override
  Future<StoredSession?> readSession() async {
    if (throwOnRead) throw StateError('keychain locked');
    return super.readSession();
  }
}

/// A store whose session and server reads fail, as a locked keychain can.
class _FailingStartupReadStore extends FakeSessionStore {
  bool failReads = false;

  @override
  Future<StoredSession?> readSession() async {
    if (failReads) throw StateError('keychain locked');
    return super.readSession();
  }

  @override
  Future<String?> readServerUrl() async {
    if (failReads) throw StateError('keychain locked');
    return super.readServerUrl();
  }
}

class _GatedReadStore extends FakeSessionStore {
  _GatedReadStore({required this.sessionRead});

  final bool sessionRead;
  final gate = Completer<void>();

  @override
  Future<StoredSession?> readSession() async {
    if (sessionRead) await gate.future;
    return super.readSession();
  }

  @override
  Future<String?> readServerUrl() async {
    if (!sessionRead) await gate.future;
    return super.readServerUrl();
  }
}

/// A store whose server URL read can be made to fail.
/// Notes how often the engine had been stopped when the next account came.
class _NextAccountAuth extends FakeAuthRepository {
  _NextAccountAuth(this._stops);

  final int Function() _stops;
  final List<int> stopsBefore = [];

  /// Thrown by the engine's sign-out itself, not by its future.
  Error? engineSignOutError;

  @override
  Future<void> signOutRunningEngine({required String sessionId}) {
    final error = engineSignOutError;
    if (error != null) throw error;
    return super.signOutRunningEngine(sessionId: sessionId);
  }

  void _note() {
    if (engineSignOutCalls > 0) stopsBefore.add(_stops());
  }

  @override
  Future<StoredSession> login({
    required String serverUrl,
    required String handle,
    required String password,
    required String platform,
    String? deviceName,
  }) {
    _note();
    return super.login(
      serverUrl: serverUrl,
      handle: handle,
      password: password,
      platform: platform,
      deviceName: deviceName,
    );
  }

  @override
  Future<StoredSession> restore({
    required String serverUrl,
    required StoredSession session,
    required bool Function() isCurrent,
  }) {
    _note();
    return super.restore(
      serverUrl: serverUrl,
      session: session,
      isCurrent: isCurrent,
    );
  }
}

class _ThrowingUrlReadStore extends FakeSessionStore {
  bool throwOnReadUrl = false;
  bool throwOnWriteUrl = false;
  bool readFails = false;

  /// Holds the next read of the session or of the address, or the next clear.
  Completer<void>? readGate;
  Completer<void>? urlGate;
  Completer<void>? clearGate;

  @override
  Future<void> clearSession() async {
    final gate = clearGate;
    clearGate = null;
    await gate?.future;
    await super.clearSession();
  }

  @override
  Future<StoredSession?> readSession() async {
    final gate = readGate;
    readGate = null;
    await gate?.future;
    if (readFails) throw StateError('keychain locked');
    return super.readSession();
  }

  @override
  Future<String?> readServerUrl() async {
    final gate = urlGate;
    urlGate = null;
    await gate?.future;
    if (throwOnReadUrl) throw StateError('secret-url-in-exception');
    return super.readServerUrl();
  }

  @override
  Future<void> writeServerUrl(String value) async {
    if (throwOnWriteUrl) throw StateError('keychain write failed');
    await super.writeServerUrl(value);
  }
}

class _FailingStartBridge extends FakeEngineBridge {
  RelayFailure? failure;

  @override
  void start({
    required String serverUrl,
    required String platform,
    String? deviceName,
  }) {
    final error = failure;
    if (error != null) throw error;
    super.start(
      serverUrl: serverUrl,
      platform: platform,
      deviceName: deviceName,
    );
  }
}

/// A store whose writes can be made to fail, simulating keychain/keystore errors.
class _ThrowingWriteStore extends FakeSessionStore {
  bool throwOnWriteUrl = false;
  bool throwOnWriteSession = false;

  @override
  Future<void> writeServerUrl(String value) async {
    if (throwOnWriteUrl) throw StateError('keychain write failed');
    await super.writeServerUrl(value);
  }

  @override
  Future<void> writeSession(StoredSession value) async {
    if (throwOnWriteSession) throw StateError('keychain write failed');
    await super.writeSession(value);
  }
}
