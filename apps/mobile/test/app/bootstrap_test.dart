import 'dart:async';

import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:relay/app/bootstrap.dart';
import 'package:relay/app/taste_switch.dart';
import 'package:relay/bridge/generated/api.dart' as bridge;
import 'package:relay/bridge/generated/api/account.dart' as bridge_account;
import 'package:relay/bridge/generated/api/chat.dart' as bridge_chat;
import 'package:relay/bridge/generated/api/taste.dart' as bridge_taste;
import 'package:relay/bridge/generated/frb_generated.dart';
import 'package:relay/core/errors/relay_failure.dart';
import 'package:relay/features/auth/application/session_controller.dart';
import 'package:relay/features/auth/application/session_state.dart';
import 'package:relay/features/auth/data/auth_repository.dart';
import 'package:relay/features/chat/data/bridge_contacts_repository.dart';
import 'package:relay/features/chat/data/chat_repository.dart';
import 'package:relay/features/chat/data/contacts_repository.dart';
import 'package:relay/features/profile/data/profile_repository.dart';
import 'package:relay/features/profile/presentation/screens/you_screen.dart';
import 'package:relay/features/taste/data/bridge_taste_repository.dart';
import 'package:relay/features/taste/data/taste_repository.dart';
import 'package:relay/features/taste/domain/taste_models.dart';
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

  void switchTo(
    String? userId, {
    String serverUrl = _server,
    String sessionId = 'session-1',
  }) => state = userId == null
      ? const SessionState(status: SessionStatus.signedOut)
      : _signedIn(userId, serverUrl: serverUrl, sessionId: sessionId);

  void reportUnsavedCredentials() =>
      state = state.copyWith(credentialsUnsaved: true);

  static const String _server = 'http://127.0.0.1:8080';

  static SessionState _signedIn(
    String userId, {
    String serverUrl = _server,
    String sessionId = 'session-1',
  }) => SessionState(
    status: SessionStatus.signedIn,
    identity: SessionIdentity(
      userId: userId,
      deviceId: 'device-1',
      sessionId: sessionId,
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

class _KeyStore implements DatabaseKeyStore {
  @override
  Future<Uint8List> readOrCreate() async => Uint8List(32);

  @override
  Future<void> delete() async {}
}

/// An engine with an open store whose streams stay open until the test ends.
class _ChatEngine extends FakeRustLibApi {
  _ChatEngine({this.onConfigure});

  final void Function()? onConfigure;
  final changes = StreamController<bridge_chat.ChatChangeEvent>.broadcast();
  final states = StreamController<bridge_chat.ChatSyncState>.broadcast();

  @override
  Future<void> crateApiChatChatConfigure({
    required String dataDir,
    required List<int> dbKey,
  }) async => onConfigure?.call();

  @override
  Future<List<bridge_chat.ChatSummary>> crateApiChatChatConversations() async =>
      const [];

  @override
  Future<void> crateApiChatChatRefreshConversations() async {}

  @override
  Stream<bridge_chat.ChatChangeEvent> crateApiChatChatChangesStream() =>
      changes.stream;

  @override
  Stream<bridge_chat.ChatSyncState> crateApiChatChatStateStream() =>
      states.stream;
}

/// An engine whose Memes area has nobody in it yet.
class _MemesEngine extends _ChatEngine {
  _MemesEngine(this.calls) : super(onConfigure: () => calls.add('configure'));

  final List<String> calls;
  final unsent = StreamController<bool>.broadcast();

  @override
  Future<bridge_taste.TasteAccessRow> crateApiTasteTasteAccess() async {
    calls.add('access');
    return const bridge_taste.TasteAccessRow(
      available: true,
      refused: false,
      answered: 0,
    );
  }

  @override
  Stream<bool> crateApiTasteTasteUnsentStream() => unsent.stream;
}

bridge_account.Me _me(String userId, String handle) => bridge_account.Me(
  userId: userId,
  handle: handle,
  email: '$handle@example.com',
);

const _offline = bridge.BridgeError(code: 'network', message: '');
const _otherServer = 'http://127.0.0.1:9090';

final Matcher _notSignedIn = throwsA(
  isA<RelayFailure>().having(
    (error) => error.code,
    'code',
    RelayErrorCode.notSignedIn,
  ),
);

/// The repositories the app itself is built with, so a missing account binding
/// in [AppServices.app] can't hide behind a test override.
Future<(ProviderContainer, _FakeSession)> _appContainer(
  FakeRustLibApi api, {
  DatabaseKeyStore? keyStore,
  bool? taste,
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
      if (keyStore != null)
        databaseKeyStoreProvider.overrideWithValue(keyStore),
      if (taste != null) tasteSwitchProvider.overrideWithValue(taste),
    ],
  );
  // The app's router listens to the session for as long as the app runs.
  container.listen(sessionControllerProvider, (previous, next) {});
  return (container, session);
}

/// Shows You over [_appContainer]. The screen stays mounted, so its provider
/// keeps a listener throughout.
Future<_FakeSession> _pumpYou(
  WidgetTester tester,
  FakeRustLibApi api, {
  bool settle = true,
}) async {
  final (container, session) = await _appContainer(api);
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

  test(
    'the app hands the database over before it restores a session',
    () async {
      TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger
          .setMockMethodCallHandler(
            const MethodChannel('plugins.flutter.io/path_provider'),
            (_) async => '/tmp/relay-chat-test',
          );
      final calls = <String>[];
      final api = FakeRustLibApi()
        ..onChatConfigure = (({required dataDir, required dbKey}) async =>
            calls.add('configure $dataDir ${dbKey.length}'))
        ..onRestore = (({required stored}) async {
          calls.add('restore');
          return stored;
        });
      final (container, _) = await _appContainer(api, keyStore: _KeyStore());

      await container
          .read(authRepositoryProvider)
          .restore(
            serverUrl: _FakeSession._server,
            session: sampleSession(),
            isCurrent: () => true,
          );

      expect(calls, ['configure /tmp/relay-chat-test 32', 'restore']);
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

  test('a chat repository ends with its session, also for the same user '
      'signing in again', () async {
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
    // Only the session is listened to, as while no chat screen is visible.
    container.listen(sessionControllerProvider, (previous, next) {});
    final old = container.read(chatRepositoryProvider);

    session.reportUnsavedCredentials();
    expect(container.read(chatRepositoryProvider), same(old));
    await old.canResetLocalData();
    expect(keys.reads, 1);

    session.switchTo(null);
    session.switchTo('user-1', sessionId: 'session-2');
    await old.canResetLocalData();
    expect(keys.reads, 1);
    final current = container.read(chatRepositoryProvider);
    expect(current, isNot(same(old)));
    await current.canResetLocalData();
    expect(keys.reads, 2);
  });

  test('a sign-out closes the chat streams at once, although the engine '
      'keeps its own open', () async {
    TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger
        .setMockMethodCallHandler(
          const MethodChannel('plugins.flutter.io/path_provider'),
          (_) async => '/tmp/relay-chat-test',
        );
    final engine = _ChatEngine();
    final (container, session) = await _appContainer(
      engine,
      keyStore: _KeyStore(),
    );
    // As the update screen's provider does for as long as the app runs.
    container.listen(chatRepositoryProvider, (_, _) {});
    final repository = container.read(chatRepositoryProvider);
    final events = <Object?>[];
    final ended = <String>[];
    for (final (name, stream) in <(String, Stream<Object?>)>[
      ('connection', repository.watchConnection()),
      ('chats', repository.watchConversations()),
    ]) {
      final subscription = stream.listen(
        events.add,
        onError: (Object error) => events.add(error),
        onDone: () => ended.add(name),
      );
      addTearDown(subscription.cancel);
    }
    await pumpEventQueue();
    engine.states.add(const bridge_chat.ChatSyncState(state: 'live'));
    await pumpEventQueue();
    expect(events, hasLength(2));
    expect(engine.states.hasListener, isTrue);
    expect(engine.changes.hasListener, isTrue);

    session.switchTo(null);
    await pumpEventQueue();

    expect(ended, unorderedEquals(['connection', 'chats']));
    expect(engine.states.hasListener, isFalse);
    expect(engine.changes.hasListener, isFalse);
    expect(events, hasLength(2));
  });

  test('Memes exists only with the build switch on', () async {
    final (container, _) = await _appContainer(FakeRustLibApi());
    expect(() => container.read(tasteRepositoryProvider), throwsA(anything));
  });

  group('Memes over the bridge (ADR-066)', () {
    late List<String> calls;
    late _MemesEngine engine;

    setUp(() {
      TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger
          .setMockMethodCallHandler(
            const MethodChannel('plugins.flutter.io/path_provider'),
            (_) async => '/tmp/relay-chat-test',
          );
      calls = [];
      engine = _MemesEngine(calls);
    });

    test('with the switch off the engine is never asked', () async {
      final (container, _) = await _appContainer(engine, keyStore: _KeyStore());
      expect(() => container.read(tasteRepositoryProvider), throwsA(anything));
      await pumpEventQueue();
      expect(calls, isEmpty);
    });

    for (final (name, userId, serverUrl) in [
      ('another account', 'user-2', _FakeSession._server),
      ('the same user id on another server', 'user-1', _otherServer),
      ('a sign-out', null, _FakeSession._server),
    ]) {
      test('$name gets its own repository; the old one says nothing', () async {
        final (container, session) = await _appContainer(
          engine,
          keyStore: _KeyStore(),
          taste: true,
        );
        final old = container.read(tasteRepositoryProvider);
        expect(old, isA<BridgeTasteRepository>());
        expect(await old.access(), isA<TasteNewcomer>());
        session.reportUnsavedCredentials();
        expect(container.read(tasteRepositoryProvider), same(old));
        final ended = <String>[];
        final events = <bool>[];
        final waiting = old.watchUnsent().listen(
          events.add,
          onDone: () => ended.add('unsent'),
        );
        addTearDown(waiting.cancel);
        await pumpEventQueue();
        engine.unsent.add(true);
        await pumpEventQueue();
        expect(events, [true]);
        calls.clear();

        session.switchTo(userId, serverUrl: serverUrl);
        final current = container.read(tasteRepositoryProvider);
        await pumpEventQueue();
        expect(current, isNot(same(old)));
        expect(ended, ['unsent']);
        await expectLater(old.access(), _notSignedIn);
        expect(calls, isEmpty);
        await current.access();
        expect(calls, ['configure', 'access']);
      });
    }
  });

  group('contacts over the bridge (ADR-063)', () {
    late FakeRustLibApi api;
    late List<String> calls;

    setUp(() {
      TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger
          .setMockMethodCallHandler(
            const MethodChannel('plugins.flutter.io/path_provider'),
            (_) async => '/tmp/relay-chat-test',
          );
      calls = [];
      api = _ChatEngine(onConfigure: () => calls.add('configure'))
        ..onChatSetBlocked = (({
          required userId,
          conversationId,
          required blocked,
        }) async => calls.add('$blocked $userId $conversationId'))
        ..onChatBlockedPeopleV2 = ({cursor}) async {
          calls.add('list $cursor');
          return const bridge_chat.BlockedPeoplePageV2(
            people: [
              bridge_chat.BlockedPersonRowV2(
                userId: 'u-2',
                handle: 'alice',
                nameHidden: false,
              ),
            ],
          );
        };
    });

    test('the app reaches the engine, which it configures once', () async {
      final (container, _) = await _appContainer(api, keyStore: _KeyStore());
      final contacts = container.read(contactsRepositoryProvider);
      expect(contacts, isA<BridgeContactsRepository>());

      await container.read(chatRepositoryProvider).watchConversations().first;
      await contacts.setBlocked(
        userId: 'u-2',
        conversationId: 'c-1',
        blocked: true,
      );
      final page = await contacts.blockedPeople();
      expect(page.people, const [
        BlockedPerson(userId: 'u-2', handle: 'alice'),
      ]);
      expect(calls, ['configure', 'true u-2 c-1', 'list null']);
    });

    for (final (name, userId, serverUrl) in [
      ('another account', 'user-2', _FakeSession._server),
      ('the same user id on another server', 'user-1', _otherServer),
      ('a sign-out', null, _FakeSession._server),
    ]) {
      test('$name gets its own repository; the old one says nothing', () async {
        final (container, session) = await _appContainer(
          api,
          keyStore: _KeyStore(),
        );
        final old = container.read(contactsRepositoryProvider);
        await old.blockedPeople();
        final gate = Completer<void>();
        api.onChatSetBlocked = ({
          required userId,
          conversationId,
          required blocked,
        }) => gate.future;
        final late = expectLater(
          old.setBlocked(userId: 'u-2', blocked: true),
          _notSignedIn,
        );
        await pumpEventQueue();
        calls.clear();

        session.switchTo(userId, serverUrl: serverUrl);
        gate.complete();
        await late;
        await expectLater(old.blockedPeople(), _notSignedIn);
        expect(calls, isEmpty);
        final current = container.read(contactsRepositoryProvider);
        expect(current, isNot(same(old)));
        await current.blockedPeople();
        expect(calls, ['configure', 'list null']);
      });
    }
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
      session.switchTo('user-1', serverUrl: _otherServer);
      await tester.pumpAndSettle();

      expect(find.text('@alice_elsewhere'), findsOneWidget);
      expect(find.text('@alice'), findsNothing);
    });

    // Someone may still hold the old repository, while the engine already
    // answers for the new account; the user id alone can't tell them apart.
    test(
      'an old repository asks nothing after a same-id server switch',
      () async {
        var calls = 0;
        Future<bridge_account.Me> answer() async {
          calls += 1;
          return _me('user-1', 'alice_elsewhere');
        }

        final (container, session) = await _appContainer(
          FakeRustLibApi()
            ..onMeCached = answer
            ..onMe = answer,
        );
        final old = container.read(profileRepositoryProvider);

        session.switchTo('user-1', serverUrl: _otherServer);

        expect(await old.cachedMe(), isNull);
        await expectLater(old.me(), _notSignedIn);
        expect(calls, 0);
        final current = container.read(profileRepositoryProvider);
        expect((await current.cachedMe())?.handle, 'alice_elsewhere');
        expect((await current.me()).handle, 'alice_elsewhere');
      },
    );

    test(
      'an old repository drops answers after a same-id server switch',
      () async {
        final cached = Completer<bridge_account.Me?>();
        final fresh = Completer<bridge_account.Me>();
        final (container, session) = await _appContainer(
          FakeRustLibApi()
            ..onMeCached = (() => cached.future)
            ..onMe = () => fresh.future,
        );
        final old = container.read(profileRepositoryProvider);
        final oldCached = old.cachedMe();
        final oldFresh = expectLater(old.me(), _notSignedIn);

        session.switchTo('user-1', serverUrl: _otherServer);
        cached.complete(_me('user-1', 'alice'));
        fresh.complete(_me('user-1', 'alice'));

        expect(await oldCached, isNull);
        await oldFresh;
      },
    );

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
