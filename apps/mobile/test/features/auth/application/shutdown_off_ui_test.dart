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

class _HeldEngineAuth extends FakeAuthRepository {
  bool engineHoldsSession = true;
  Completer<void>? logoutEntered;

  @override
  Future<void> logout({
    required String serverUrl,
    required String sessionId,
  }) async {
    logoutCalls += 1;
    final entered = logoutEntered;
    if (entered != null && !entered.isCompleted) entered.complete();
    throw const RelayFailure(RelayErrorCode.network);
  }

  @override
  Future<void> signOutRunningEngine({required String sessionId}) async {}

  @override
  Future<SessionIdentity?> signedInIdentity() async =>
      engineHoldsSession ? sampleSession().identity : null;
}

Future<
  (
    ProviderContainer,
    SessionController,
    FakeEngineBridge,
    FakeSessionStore,
    _HeldEngineAuth,
  )
>
_signedInController() async {
  final bridge = FakeEngineBridge();
  final store = FakeSessionStore()
    ..serverUrl = 'http://127.0.0.1:8080'
    ..session = sampleSession();
  final auth = _HeldEngineAuth();
  final engine = EngineService(
    bridge: bridge,
    sessionStore: store,
    platform: 'android',
  );
  await engine.ensureStarted();
  final container = ProviderContainer(
    overrides: [
      authRepositoryProvider.overrideWithValue(auth),
      sessionStoreProvider.overrideWithValue(store),
      engineServiceProvider.overrideWithValue(engine),
    ],
  );
  final controller = container.read(sessionControllerProvider.notifier);
  await controller.restore();
  expect(
    container.read(sessionControllerProvider).status,
    SessionStatus.signedIn,
  );
  return (container, controller, bridge, store, auth);
}

void main() {
  test('sign-out with an incomplete stop still ends signed out with cleared credentials', () async {
    final (container, controller, bridge, store, auth) =
        await _signedInController();
    addTearDown(container.dispose);
    addTearDown(container.read(engineServiceProvider)!.dispose);

    bridge.stayRunningOnShutdownFailure = true;
    bridge.shutdownFailure = const RelayFailure(RelayErrorCode.internal);
    final gate = bridge.shutdownGate = Completer<void>();
    final entered = bridge.shutdownEntered = Completer<void>();
    final logoutFuture = controller.logout();
    await entered.future;
    gate.complete();
    await logoutFuture;

    final state = container.read(sessionControllerProvider);
    expect(state.status, SessionStatus.signedOut);
    expect(state.credentialsNotCleared, isFalse);
    expect(store.session, isNull);
    expect(auth.logoutCalls, 1);
  });

  test(
    'a second sign-out while shutdown is held open finishes cleanly',
    () async {
      final (container, controller, bridge, store, auth) =
          await _signedInController();
      addTearDown(container.dispose);
      addTearDown(container.read(engineServiceProvider)!.dispose);

      final gate = bridge.shutdownGate = Completer<void>();
      final entered = bridge.shutdownEntered = Completer<void>();
      final first = controller.logout();
      await entered.future;
      final secondLogout = auth.logoutEntered = Completer<void>();
      final second = controller.logout();
      await secondLogout.future;
      await pumpEventQueue();

      expect(bridge.calls.where((c) => c == 'shutdown'), hasLength(1));

      bridge.shutdownGate = null;
      gate.complete();
      await Future.wait([first, second]);

      expect(
        container.read(sessionControllerProvider).status,
        SessionStatus.signedOut,
      );
      expect(store.session, isNull);
    },
  );

  test(
    'sign-in while sign-out shutdown is held open waits and signs in once done',
    () async {
      final (container, controller, bridge, store, auth) =
          await _signedInController();
      addTearDown(container.dispose);
      addTearDown(container.read(engineServiceProvider)!.dispose);

      final gate = bridge.shutdownGate = Completer<void>();
      final entered = bridge.shutdownEntered = Completer<void>();
      final loggingOut = controller.logout();
      await entered.future;

      final replacement = sampleSession(refreshToken: 'next-login');
      auth.loginResult = replacement;
      final loggingIn = controller.login(
        serverUrl: 'http://127.0.0.1:8080',
        handle: 'alice',
        password: 'password123',
      );
      await pumpEventQueue();
      expect(auth.loginCalls, 0);

      bridge.shutdownGate = null;
      gate.complete();
      await loggingOut;
      final ok = await loggingIn;

      expect(ok, isTrue);
      expect(
        container.read(sessionControllerProvider).status,
        SessionStatus.signedIn,
      );
      expect(store.session, replacement);
    },
  );

  test('sign-out when begin_shutdown fails keeps the old session out until begin works', () async {
    final (container, controller, bridge, store, _) =
        await _signedInController();
    addTearDown(container.dispose);
    addTearDown(container.read(engineServiceProvider)!.dispose);

    final engine = container.read(engineServiceProvider)!;
    final oldSession = sampleSession(refreshToken: 'held-in-engine');
    bridge.emit(EngineSessionEvent.rotated(oldSession));
    await pumpEventQueue();
    await engine.flushEvents();
    expect(store.session, oldSession);

    bridge.failBeginShutdown = true;
    await controller.logout();
    expect(
      container.read(sessionControllerProvider).status,
      SessionStatus.signedOut,
    );
    expect(store.session, isNull);

    await expectLater(
      engine.ensureStarted(),
      throwsA(
        isA<RelayFailure>().having(
          (f) => f.code,
          'code',
          RelayErrorCode.internal,
        ),
      ),
    );
    expect(bridge.calls.where((c) => c == 'sessionStream'), hasLength(1));
    expect(store.session, isNull);

    bridge.failBeginShutdown = false;
    await engine.ensureStarted();
    await pumpEventQueue();
    await engine.flushEvents();
    expect(store.session, isNull);
  });
}
