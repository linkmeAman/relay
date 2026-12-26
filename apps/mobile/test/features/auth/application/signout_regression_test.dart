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

class _ClearFailureStore extends FakeSessionStore {
  bool failClear = false;
  Completer<void>? clearGate;
  Completer<void>? sessionReadGate;
  Completer<void>? serverReadGate;

  @override
  Future<StoredSession?> readSession() async {
    await sessionReadGate?.future;
    return super.readSession();
  }

  @override
  Future<String?> readServerUrl() async {
    await serverReadGate?.future;
    return super.readServerUrl();
  }

  @override
  Future<void> clearSession() async {
    await clearGate?.future;
    if (failClear) throw StateError('clear failed');
    await super.clearSession();
  }
}

void main() {
  const server = 'http://127.0.0.1:8080';

  for (final scenario in ['no report', 'old report', 'report', 'slow server']) {
    testWidgets('bounded first sign-out: $scenario', (tester) async {
      final bridge = FakeEngineBridge();
      final store = FakeSessionStore()..serverUrl = server;
      final auth = FakeAuthRepository();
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
        await tester.runAsync(engine.dispose);
      });
      final controller = container.read(sessionControllerProvider.notifier);
      await controller.login(
        serverUrl: server,
        handle: 'alice',
        password: 'password',
      );
      auth.engineIdentity = sampleSession().identity;
      if (scenario == 'old report') {
        bridge.emit(const EngineSessionEvent.signedOut());
        await tester.pump();
        // A new sign-in makes the earlier report irrelevant to this sign-out.
        await controller.login(
          serverUrl: server,
          handle: 'alice',
          password: 'password',
        );
        auth.engineIdentity = sampleSession().identity;
      }
      final gate = auth.logoutGate = Completer<void>();
      if (scenario == 'report' || scenario == 'slow server') {
        auth.onLogout = () {
          auth.engineIdentity = null;
          bridge.emit(const EngineSessionEvent.signedOut());
        };
      } else {
        auth.onEngineSignOut = () => auth.engineIdentity = null;
      }
      var done = false;
      unawaited(controller.logout().then((_) => done = true));
      await tester.pump();
      if (scenario == 'slow server') {
        await tester.pump(const Duration(seconds: 25));
        expect(done, isFalse);
        gate.complete();
        await tester.pump();
        expect(bridge.calls.where((call) => call == 'shutdown'), isEmpty);
      } else {
        await tester.pump(
          scenario == 'report'
              ? SessionController.signOutAnswerLimit
              : SessionController.localSignOutLimit,
        );
        await tester.pump();
        expect(auth.engineSignOutCalls, scenario == 'report' ? 0 : 1);
      }
      expect(done, isTrue);
      expect(store.session, isNull);
      expect(
        container.read(sessionControllerProvider).status,
        SessionStatus.signedOut,
      );
      if (!gate.isCompleted) gate.complete();
      await tester.pump();
    });
  }

  for (final lateError in [false, true]) {
    testWidgets(
      'late ${lateError ? 'error' : 'answer'} leaves new sign-in alone',
      (tester) async {
        final store = FakeSessionStore()..serverUrl = server;
        final auth = FakeAuthRepository();
        final container = ProviderContainer(
          overrides: [
            authRepositoryProvider.overrideWithValue(auth),
            sessionStoreProvider.overrideWithValue(store),
          ],
        );
        addTearDown(container.dispose);
        final controller = container.read(sessionControllerProvider.notifier);
        await controller.login(
          serverUrl: server,
          handle: 'alice',
          password: 'password',
        );
        final gate = auth.logoutGate = Completer<void>();
        unawaited(controller.logout());
        await tester.pump();
        await tester.pump(SessionController.localSignOutLimit);
        await tester.pump();
        final next = sampleSession(refreshToken: 'new');
        auth.loginResult = next;
        expect(
          await controller.login(
            serverUrl: server,
            handle: 'bob',
            password: 'password',
          ),
          isTrue,
        );
        if (lateError) {
          gate.completeError(StateError('late'));
        } else {
          gate.complete();
        }
        await tester.pump();
        expect(store.session, next);
        expect(
          container.read(sessionControllerProvider).status,
          SessionStatus.signedIn,
        );
      },
    );
  }

  testWidgets('refused first call asks for the session the engine holds', (
    tester,
  ) async {
    final store = FakeSessionStore()..serverUrl = server;
    final auth = FakeAuthRepository();
    final container = ProviderContainer(
      overrides: [
        authRepositoryProvider.overrideWithValue(auth),
        sessionStoreProvider.overrideWithValue(store),
      ],
    );
    addTearDown(container.dispose);
    final controller = container.read(sessionControllerProvider.notifier);
    await controller.login(
      serverUrl: server,
      handle: 'alice',
      password: 'password',
    );
    const held = StoredSession(
      userId: 'u',
      deviceId: 'd',
      sessionId: 'other',
      refreshToken: 'r',
      serverUrl: server,
    );
    auth.engineIdentity = held.identity;
    auth.refuseMismatchedLogout = true;
    auth.onEngineSignOut = () => auth.engineIdentity = null;
    await controller.logout();
    expect(auth.signedOutSessions, ['session-1', 'other']);
  });

  for (final read in ['session', 'server']) {
    testWidgets('sign-out limits a hanging $read read', (tester) async {
      final store = _ClearFailureStore()
        ..serverUrl = server
        ..session = sampleSession();
      final auth = FakeAuthRepository();
      final container = ProviderContainer(
        overrides: [
          authRepositoryProvider.overrideWithValue(auth),
          sessionStoreProvider.overrideWithValue(store),
        ],
      );
      addTearDown(container.dispose);
      final gate = Completer<void>();
      if (read == 'session') {
        store.sessionReadGate = gate;
      } else {
        store.serverReadGate = gate;
      }
      var done = false;
      unawaited(
        container
            .read(sessionControllerProvider.notifier)
            .logout()
            .then((_) => done = true),
      );
      await tester.pump();
      expect(done, isFalse);
      await tester.pump(SessionController.restoreTimeout);
      await tester.pump();
      expect(done, isTrue);
      expect(store.session, isNull);
      expect(
        container.read(sessionControllerProvider).status,
        SessionStatus.signedOut,
      );
      gate.complete();
      await tester.pump();
    });
  }

  testWidgets(
    'restore clears debt after a newer login skips sign-out clearing',
    (tester) async {
      final store = _ClearFailureStore()..serverUrl = server;
      final auth = FakeAuthRepository();
      final container = ProviderContainer(
        overrides: [
          authRepositoryProvider.overrideWithValue(auth),
          sessionStoreProvider.overrideWithValue(store),
        ],
      );
      addTearDown(container.dispose);
      final controller = container.read(sessionControllerProvider.notifier);
      Future<bool> login() => controller.login(
        serverUrl: server,
        handle: 'alice',
        password: 'password',
      );
      expect(await login(), isTrue);
      final write = store.writeSessionGate = Completer<void>();
      final previous = login();
      await tester.pump();
      final signingOut = controller.logout();
      await tester.pump();
      final loginGate = auth.loginGate = Completer<void>();
      final successor = login();
      await tester.pump();
      write.complete();
      await tester.pump();
      await previous;
      await signingOut;
      expect(store.clearCalls, 0);
      expect(store.session, isNotNull);
      await controller.restore();
      expect(store.session, isNull);
      expect(
        container.read(sessionControllerProvider).status,
        SessionStatus.signedOut,
      );
      expect(container.read(sessionControllerProvider).busy, isFalse);
      loginGate.complete();
      await successor;
    },
  );

  testWidgets('failed login returns while owed clearing waits', (tester) async {
    final store = _ClearFailureStore()..serverUrl = server;
    final auth = FakeAuthRepository();
    final container = ProviderContainer(
      overrides: [
        authRepositoryProvider.overrideWithValue(auth),
        sessionStoreProvider.overrideWithValue(store),
      ],
    );
    addTearDown(container.dispose);
    final controller = container.read(sessionControllerProvider.notifier);
    Future<bool> login() => controller.login(
      serverUrl: server,
      handle: 'alice',
      password: 'password',
    );
    expect(await login(), isTrue);
    final write = store.writeSessionGate = Completer<void>();
    final previous = login();
    await tester.pump();
    final signingOut = controller.logout();
    await tester.pump();
    auth.failures['login'] = failure(RelayErrorCode.unauthorized);
    final clear = store.clearGate = Completer<void>();
    var returned = false;
    unawaited(login().then((_) => returned = true));
    await tester.pump();
    expect(returned, isTrue);
    write.complete();
    await tester.pump();
    await previous;
    await signingOut;
    expect(store.session, isNotNull);
    clear.complete();
    await tester.pump();
    expect(store.session, isNull);
  });

  for (final result in [
    'password',
    'network',
    'success',
    'two logins',
    'clear failure',
    'restore',
  ]) {
    testWidgets('skipped clear survives $result', (tester) async {
      final store = _ClearFailureStore()..serverUrl = server;
      final auth = FakeAuthRepository();
      final container = ProviderContainer(
        overrides: [
          authRepositoryProvider.overrideWithValue(auth),
          sessionStoreProvider.overrideWithValue(store),
        ],
      );
      addTearDown(container.dispose);
      final controller = container.read(sessionControllerProvider.notifier);
      Future<bool> login() => controller.login(
        serverUrl: server,
        handle: 'alice',
        password: 'password',
      );
      expect(await login(), isTrue);
      final write = store.writeSessionGate = Completer<void>();
      final previous = login();
      await tester.pump();
      final signingOut = controller.logout();
      await tester.pump();
      final next = sampleSession(refreshToken: 'new');
      auth.loginResult = next;
      if (result != 'success' && result != 'restore') {
        auth.failures['login'] = failure(
          result == 'network'
              ? RelayErrorCode.network
              : RelayErrorCode.unauthorized,
        );
      }
      store.failClear = result == 'clear failure';
      Future<bool>? successor;
      Future<void>? restoring;
      if (result == 'restore') {
        restoring = controller.restore();
      } else {
        successor = login();
        if (result == 'two logins') {
          await tester.pump();
          successor = login();
        }
      }
      await tester.pump();
      write.complete();
      await tester.pump();
      await previous;
      await signingOut;
      if (successor != null) await successor;
      if (restoring != null) await restoring;
      await tester.pump();
      if (result == 'success') {
        expect(store.session, next);
      } else if (result == 'clear failure') {
        expect(
          container.read(sessionControllerProvider).credentialsNotCleared,
          isTrue,
        );
      } else {
        expect(store.session, isNull);
        final restarted = ProviderContainer(
          overrides: [
            authRepositoryProvider.overrideWithValue(auth),
            sessionStoreProvider.overrideWithValue(store),
          ],
        );
        addTearDown(restarted.dispose);
        await restarted.read(sessionControllerProvider.notifier).restore();
        expect(
          restarted.read(sessionControllerProvider).status,
          SessionStatus.signedOut,
        );
      }
    });
  }
}
