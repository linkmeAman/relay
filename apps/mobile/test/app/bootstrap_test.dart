import 'dart:async';
import 'dart:typed_data';

import 'package:flutter/widgets.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:relay/app/bootstrap.dart';
import 'package:relay/bridge/generated/api.dart' as bridge;
import 'package:relay/bridge/generated/api/account.dart' as bridge_account;
import 'package:relay/bridge/generated/frb_generated.dart';
import 'package:relay/core/errors/relay_failure.dart';
import 'package:relay/features/auth/application/session_controller.dart';
import 'package:relay/features/auth/application/session_state.dart';
import 'package:relay/features/chat/data/chat_repository.dart';
import 'package:relay/features/profile/presentation/screens/you_screen.dart';
import 'package:relay/services/engine/engine_service.dart';
import 'package:relay/services/secure_storage/database_key_store.dart';
import 'package:relay/services/secure_storage/session_store.dart';

import '../services/engine/engine_service_test.dart';
import '../support/fake_rust_lib_api.dart';
import '../support/fakes.dart';
import '../support/pump.dart';

class _FailingInitBridge extends FakeEngineBridge {
  @override
  Future<void> init() async =>
      throw const RelayFailure(RelayErrorCode.internal);
}

class _FailingReadServerStore extends FakeSessionStore {
  @override
  Future<String?> readServerUrl() async =>
      throw const RelayFailure(RelayErrorCode.storage);
}

class _FailingStartBridge extends FakeEngineBridge {
  @override
  void start({
    required String serverUrl,
    required String platform,
    String? deviceName,
  }) {
    throw const RelayFailure(RelayErrorCode.internal);
  }
}

class _FakeSession extends SessionController {
  @override
  SessionState build() => _signedIn('user-1');

  void switchTo(String? userId, {String serverUrl = _server}) =>
      state = userId == null
      ? const SessionState(status: SessionStatus.signedOut)
      : _signedIn(userId, serverUrl: serverUrl);

  void reportUnsavedCredentials() =>
      state = state.copyWith(credentialsUnsaved: true);

  static const String _server = 'http://127.0.0.1:8080';

  static SessionState _signedIn(String userId, {String serverUrl = _server}) =>
      SessionState(
        status: SessionStatus.signedIn,
        identity: SessionIdentity(
          userId: userId,
          deviceId: 'device-1',
          sessionId: 'session-1',
          serverUrl: serverUrl,
        ),
      );
}

/// Only the signed-in account's repository reads the key for a reset.
class _UnreadableKeyStore implements DatabaseKeyStore {
  int reads = 0;

  @override
  Future<Uint8List> readOrCreate() async {
    reads += 1;
    throw const DatabaseKeyCorrupted();
  }

  @override
  Future<void> delete() async {}
}

bridge_account.Me _me(String userId, String handle) => bridge_account.Me(
  userId: userId,
  handle: handle,
  email: '$handle@example.com',
);

const _offline = bridge.BridgeError(code: 'network', message: '');

/// Shows You over the repositories the app itself is built with, so a missing
/// account binding in [AppServices.app] can't hide behind a test override.
/// The screen stays mounted, so its provider keeps a listener throughout.
Future<_FakeSession> _pumpYou(
  WidgetTester tester,
  FakeRustLibApi api, {
  bool settle = true,
}) async {
  RustLib.initMock(api: api);
  addTearDown(RustLib.dispose);
  final services = await bootstrap(
    sessionStore: FakeSessionStore(),
    bridge: FakeEngineBridge(),
    platform: 'android',
    deviceName: 'Relay Android',
  );
  addTearDown(services.engineService.dispose);
  final session = _FakeSession();
  final container = ProviderContainer.test(
    overrides: [
      ...services.app(const SizedBox.shrink()).overrides,
      sessionControllerProvider.overrideWith(() => session),
    ],
  );
  // The app's router listens to the session for as long as the app runs.
  container.listen(sessionControllerProvider, (previous, next) {});
  await tester.pumpWidget(
    UncontrolledProviderScope(
      container: container,
      child: relayTestApp(const YouScreen()),
    ),
  );
  // A header still loading spins forever, so it can't settle.
  settle ? await tester.pumpAndSettle() : await tester.pump();
  return session;
}

void main() {
  tearDown(() => debugDefaultServerUrlOverride = null);

  test('a valid stored server starts the engine', () async {
    final bridge = FakeEngineBridge();
    final store = FakeSessionStore()..serverUrl = 'http://127.0.0.1:8080';
    final services = await bootstrap(
      sessionStore: store,
      bridge: bridge,
      platform: 'android',
      deviceName: 'Relay Android',
    );
    addTearDown(services.engineService.dispose);

    expect(services.engineService.serverConfigured, isTrue);
    expect(services.engineService.currentServerUrl, 'http://127.0.0.1:8080');
    expect(bridge.startedUrls, ['http://127.0.0.1:8080']);
  });

  test(
    'an invalid stored server does not throw and leaves no server',
    () async {
      final bridge = FakeEngineBridge()..invalidUrls.add('not-a-url');
      final store = FakeSessionStore()..serverUrl = 'not-a-url';
      final services = await bootstrap(
        sessionStore: store,
        bridge: bridge,
        platform: 'android',
        deviceName: 'Relay Android',
      );
      addTearDown(services.engineService.dispose);

      // The app starts anyway; Welcome then asks for a server (`ADR-033` §2).
      expect(services.engineService.serverConfigured, isFalse);
      expect(bridge.startedUrls, isEmpty);
    },
  );

  test('a release build with no default server starts nothing', () async {
    debugDefaultServerUrlOverride = '';
    final bridge = FakeEngineBridge();
    final services = await bootstrap(
      sessionStore: FakeSessionStore(),
      bridge: bridge,
      platform: 'android',
      deviceName: 'Relay Android',
    );
    addTearDown(services.engineService.dispose);

    expect(services.engineService.serverConfigured, isFalse);
    expect(bridge.calls, ['init']);
  });

  testWidgets('the app tree shares the one engine and session store', (
    tester,
  ) async {
    final store = FakeSessionStore()..serverUrl = 'http://127.0.0.1:8080';
    final services = await bootstrap(
      sessionStore: store,
      bridge: FakeEngineBridge(),
      platform: 'android',
      deviceName: 'Relay Android',
    );
    addTearDown(services.engineService.dispose);
    EngineService? seenEngine;
    SessionStore? seenStore;

    await tester.pumpWidget(
      services.app(
        Consumer(
          builder: (context, ref, child) {
            seenEngine = ref.watch(engineServiceProvider);
            seenStore = ref.watch(sessionStoreProvider);
            return const SizedBox.shrink();
          },
        ),
      ),
    );

    expect(seenEngine, same(services.engineService));
    expect(seenStore, same(store));
  });

  test(
    'a failed stored server read starts no engine so restore can report it',
    () async {
      final bridge = FakeEngineBridge();
      final store = _FailingReadServerStore()
        ..serverUrl = 'http://127.0.0.1:8080';
      final services = await bootstrap(
        sessionStore: store,
        bridge: bridge,
        platform: 'android',
        deviceName: 'Relay Android',
      );
      addTearDown(services.engineService.dispose);

      expect(services.engineService.serverConfigured, isFalse);
      expect(services.engineService.currentServerUrl, isNull);
      expect(bridge.startedUrls, isEmpty);
      expect(bridge.calls, ['init']);
    },
  );

  test('a local data reset belongs to the signed-in account', () async {
    final services = await bootstrap(
      sessionStore: FakeSessionStore(),
      bridge: FakeEngineBridge(),
      platform: 'android',
      deviceName: 'Relay Android',
    );
    addTearDown(services.engineService.dispose);
    final session = _FakeSession();
    final keys = _UnreadableKeyStore();
    final container = ProviderContainer.test(
      overrides: [
        ...services.app(const SizedBox.shrink()).overrides,
        sessionControllerProvider.overrideWith(() => session),
        databaseKeyStoreProvider.overrideWithValue(keys),
      ],
    );

    final first = container.read(chatRepositoryProvider);
    await first.canResetLocalData();
    expect(keys.reads, 1);

    session.switchTo('user-2');
    await first.canResetLocalData();
    expect(keys.reads, 1);
    await container.read(chatRepositoryProvider).canResetLocalData();
    expect(keys.reads, 2);

    session.switchTo(null);
    await container.read(chatRepositoryProvider).canResetLocalData();
    expect(keys.reads, 2);
  });

  group('You never shows another account (UX-33)', () {
    testWidgets('after an account change it shows the new account', (
      tester,
    ) async {
      var current = _me('user-1', 'alice');
      final api = FakeRustLibApi()
        ..onMeCached = (() async => null)
        ..onMe = () async => current;
      final session = await _pumpYou(tester, api);
      expect(find.text('@alice'), findsOneWidget);

      current = _me('user-2', 'bob');
      session.switchTo('user-2');
      await tester.pumpAndSettle();

      expect(find.text('@bob'), findsOneWidget);
      expect(find.text('@alice'), findsNothing);
      expect(find.text('alice@example.com'), findsNothing);
    });

    testWidgets('offline after an account change it shows no old details', (
      tester,
    ) async {
      var online = true;
      final api = FakeRustLibApi()
        ..onMeCached = (() async => null)
        ..onMe = () async => online ? _me('user-1', 'alice') : throw _offline;
      final session = await _pumpYou(tester, api);
      expect(find.text('@alice'), findsOneWidget);

      online = false;
      session.switchTo('user-2');
      await tester.pumpAndSettle();

      expect(find.text('@alice'), findsNothing);
      expect(find.text('Retry'), findsOneWidget);
    });

    testWidgets('saved details of another user are not used', (tester) async {
      final api = FakeRustLibApi()
        ..onMeCached = (() async => _me('user-9', 'mallory'))
        ..onMe = () async => throw _offline;
      await _pumpYou(tester, api);

      expect(find.text('@mallory'), findsNothing);
      expect(find.text('Retry'), findsOneWidget);
    });

    testWidgets('a late answer of the old account is thrown away', (
      tester,
    ) async {
      final oldAnswer = Completer<bridge_account.Me>();
      var answer = oldAnswer.future;
      final api = FakeRustLibApi()
        ..onMeCached = (() async => null)
        ..onMe = () => answer;
      final session = await _pumpYou(tester, api, settle: false);

      answer = Future.value(_me('user-2', 'bob'));
      session.switchTo('user-2');
      for (var i = 0; i < 5; i++) {
        await tester.pump();
      }
      expect(find.text('@bob'), findsOneWidget);

      oldAnswer.complete(_me('user-1', 'alice'));
      await tester.pumpAndSettle();
      expect(find.text('@bob'), findsOneWidget);
      expect(find.text('@alice'), findsNothing);
    });

    testWidgets('signing out removes the details', (tester) async {
      final api = FakeRustLibApi()
        ..onMeCached = (() async => _me('user-1', 'alice'))
        ..onMe = () async => _me('user-1', 'alice');
      final session = await _pumpYou(tester, api);
      expect(find.text('@alice'), findsOneWidget);

      session.switchTo(null);
      await tester.pumpAndSettle();

      expect(find.text('@alice'), findsNothing);
    });

    testWidgets('the same user id on another server is another account', (
      tester,
    ) async {
      var current = _me('user-1', 'alice');
      final api = FakeRustLibApi()
        ..onMeCached = (() async => null)
        ..onMe = () async => current;
      final session = await _pumpYou(tester, api);

      current = _me('user-1', 'alice_elsewhere');
      session.switchTo('user-1', serverUrl: 'http://127.0.0.1:9090');
      await tester.pumpAndSettle();

      expect(find.text('@alice_elsewhere'), findsOneWidget);
      expect(find.text('@alice'), findsNothing);
    });

    testWidgets('a session change of the same account asks nothing again', (
      tester,
    ) async {
      var calls = 0;
      final api = FakeRustLibApi()
        ..onMeCached = (() async => null)
        ..onMe = () async {
          calls += 1;
          return _me('user-1', 'alice');
        };
      final session = await _pumpYou(tester, api);

      session.reportUnsavedCredentials();
      await tester.pumpAndSettle();

      expect(calls, 1);
      expect(find.text('@alice'), findsOneWidget);
    });
  });

  for (final (name, store, bridge, code) in [
    ('init', FakeSessionStore(), _FailingInitBridge(), RelayErrorCode.internal),
    (
      'engine start',
      FakeSessionStore()..serverUrl = 'https://example.test',
      _FailingStartBridge(),
      RelayErrorCode.internal,
    ),
  ]) {
    test('$name failure propagates', () async {
      await expectLater(
        bootstrap(
          sessionStore: store,
          bridge: bridge,
          platform: 'android',
          deviceName: 'Relay Android',
        ),
        throwsA(
          isA<RelayFailure>().having((error) => error.code, 'code', code),
        ),
      );
    });
  }
}
