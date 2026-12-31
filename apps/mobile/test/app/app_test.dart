import 'dart:async';

import 'package:flutter/services.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:relay/app/app.dart';
import 'package:relay/app/bootstrap.dart';
import 'package:relay/bridge/generated/api.dart' as bridge;
import 'package:relay/bridge/generated/api/account.dart' as bridge_account;
import 'package:relay/bridge/generated/api/chat.dart' as bridge_chat;
import 'package:relay/bridge/generated/api/draft.dart' as bridge_draft;
import 'package:relay/bridge/generated/frb_generated.dart';
import 'package:relay/core/errors/relay_failure.dart';
import 'package:relay/core/ui/components/relay_avatar_button.dart';
import 'package:relay/features/auth/application/session_controller.dart';
import 'package:relay/features/auth/application/session_state.dart';
import 'package:relay/features/auth/data/auth_repository.dart';
import 'package:relay/features/auth/presentation/screens/welcome_screen.dart';
import 'package:relay/features/chat/application/chat_providers.dart';
import 'package:relay/features/chat/data/chat_repository.dart';
import 'package:relay/features/chat/presentation/screens/chats_screen.dart';
import 'package:relay/features/chat/presentation/screens/conversation_screen.dart';
import 'package:relay/features/profile/data/profile_repository.dart';
import 'package:relay/services/engine/engine_service.dart';
import 'package:relay/services/secure_storage/database_key_store.dart';
import 'package:relay/services/secure_storage/session_store.dart';

import '../services/engine/engine_service_test.dart';
import '../support/chat_fakes.dart';
import '../support/fake_rust_lib_api.dart';
import '../support/fakes.dart';

const _server = 'http://127.0.0.1:8080';

/// The whole app over fakes, with the real session controller, so an unsent
/// text that outlives its account can't hide behind a test override.
class _App {
  late final auth = FakeAuthRepository()..onLogout = chat.endSession;
  final store = FakeSessionStore()..session = sampleSession();
  final chat = FakeChatRepository()..messages = {'c-1': const []};
  late final bridge = _EngineBridge(chat);
  late final EngineService engine = EngineService(
    bridge: bridge,
    sessionStore: store,
    platform: 'android',
  );
  late final ProviderContainer container = ProviderContainer(
    overrides: [
      authRepositoryProvider.overrideWithValue(auth),
      sessionStoreProvider.overrideWithValue(store),
      engineServiceProvider.overrideWithValue(engine),
      chatRepositoryProvider.overrideWithValue(chat),
      profileRepositoryProvider.overrideWithValue(FakeProfileRepository()),
    ],
  );

  SessionController get session =>
      container.read(sessionControllerProvider.notifier);

  /// Whether anything of the chat's composer is still in memory.
  bool get holdsText => container.read(composerProvider('c-1').exists);

  Future<void> login() {
    chat.endSession();
    return session.login(
      serverUrl: _server,
      handle: 'alice',
      password: 'password123',
    );
  }

  /// The engine signs out by itself: it removes the unsent text first.
  void forceSignOut() {
    chat.endSession();
    bridge.emit(const EngineSessionEvent.signedOut());
  }
}

/// Notes which draft commands had started when the engine was paused.
class _EngineBridge extends FakeEngineBridge {
  _EngineBridge(this._chat);

  final FakeChatRepository _chat;
  List<String>? startedBeforePause;

  @override
  void pause() {
    startedBeforePause = [..._chat.draftCalls];
    super.pause();
  }
}

Future<_App> _pumpApp(WidgetTester tester) async {
  final app = _App();
  addTearDown(app.engine.dispose);
  addTearDown(app.container.dispose);
  await app.engine.ensureStarted();
  await tester.pumpWidget(
    UncontrolledProviderScope(
      container: app.container,
      child: const RelayApp(),
    ),
  );
  await tester.pumpAndSettle();
  expect(find.byType(ChatsScreen), findsOneWidget);
  return app;
}

class _KeyStore implements DatabaseKeyStore {
  @override
  Future<Uint8List> readOrCreate() async => Uint8List(32);

  @override
  Future<void> delete() async {}
}

/// An engine that holds one empty chat with alice.
class _ChatEngine extends FakeRustLibApi {
  var _states = StreamController<bridge_chat.ChatSyncState>.broadcast();
  final sent = <String>[];
  int configureCalls = 0;

  /// When set, `configure` waits on it.
  Completer<void>? configureGate;

  static final _alice = bridge_chat.ChatSummary(
    peerDeleted: false,
    id: 'c-1',
    peerUserId: 'user-9',
    peerHandle: 'alice',
    lastSequence: BigInt.zero,
    lastActivity: '2026-12-08T10:05:00Z',
    lastMessageKind: 'none',
    lastMessageState: 'none',
    unreadCount: 0,
    lastReadSequence: BigInt.zero,
    peerDeliveredSequence: BigInt.zero,
    peerReadSequence: BigInt.zero,
  );

  /// Ends the state stream as a restart does, so the app configures it again.
  void restart() {
    final old = _states;
    _states = StreamController<bridge_chat.ChatSyncState>.broadcast();
    unawaited(old.close());
  }

  @override
  Future<void> crateApiChatChatConfigure({
    required String dataDir,
    required List<int> dbKey,
  }) async {
    configureCalls += 1;
    await configureGate?.future;
  }

  @override
  Future<List<bridge_chat.ChatSummary>> crateApiChatChatConversations() async =>
      [_alice];

  @override
  Future<bridge_chat.ChatSummary?> crateApiChatChatConversation({
    required String conversationId,
  }) async => _alice;

  @override
  Future<List<bridge_chat.ChatMessageV2>> crateApiChatChatMessagesV2({
    required String conversationId,
    BigInt? before,
    required int limit,
  }) async => const [];

  @override
  Future<List<bridge_chat.PendingMessage>> crateApiChatChatPending({
    required String conversationId,
  }) async => const [];

  @override
  Future<void> crateApiChatChatRefreshConversations() async {}

  @override
  Future<bridge_draft.OpenedDraft> crateApiDraftDraftOpen({
    required String conversationId,
  }) async =>
      bridge_draft.OpenedDraft(ticket: BigInt.one, text: '', sendId: 's-1');

  @override
  Future<bridge_draft.DraftSaveResult> crateApiDraftDraftSave({
    required String conversationId,
    required BigInt ticket,
    required String text,
    required bool leaving,
  }) async => bridge_draft.DraftSaveResult.saved;

  @override
  Future<bridge_draft.DraftSendResult> crateApiDraftDraftSend({
    required String conversationId,
    required BigInt ticket,
    required String sendId,
    required String text,
  }) async {
    sent.add(text);
    return const bridge_draft.DraftSendResult(
      kind: bridge_draft.DraftSendKind.sent,
      sendId: 's-2',
      draftKept: false,
    );
  }

  @override
  Stream<bridge_chat.ChatChangeEvent> crateApiChatChatChangesStream() =>
      StreamController<bridge_chat.ChatChangeEvent>.broadcast().stream;

  @override
  Stream<bridge_chat.ChatSyncState> crateApiChatChatStateStream() =>
      _states.stream;
}

Future<void> _openChat(WidgetTester tester) async {
  await tester.tap(find.text('@alice'));
  await tester.pumpAndSettle();
}

Future<void> _leaveChat(WidgetTester tester) async {
  await tester.tap(find.byTooltip('Back'));
  await tester.pumpAndSettle();
}

/// Types [text] into the chat and goes back to Chats.
Future<void> _writeAndLeave(WidgetTester tester, String text) async {
  await _openChat(tester);
  await tester.enterText(find.byType(TextField), text);
  await tester.pump();
  await _leaveChat(tester);
}

String _composerText(WidgetTester tester) =>
    tester.widget<TextField>(find.byType(TextField)).controller!.text;

void _toBackground(WidgetTester tester) => const [
  AppLifecycleState.inactive,
  AppLifecycleState.hidden,
  AppLifecycleState.paused,
].forEach(tester.binding.handleAppLifecycleStateChanged);

void main() {
  group('unsent text and the background (ADR-061)', () {
    setUp(() {
      final binding = TestWidgetsFlutterBinding.instance;
      addTearDown(
        () => const [
          AppLifecycleState.hidden,
          AppLifecycleState.inactive,
          AppLifecycleState.resumed,
        ].forEach(binding.handleAppLifecycleStateChanged),
      );
    });

    testWidgets('DT-50 its save starts before the engine is paused', (
      tester,
    ) async {
      final app = await _pumpApp(tester);
      tester.binding.handleAppLifecycleStateChanged(AppLifecycleState.resumed);
      await _openChat(tester);
      await tester.enterText(find.byType(TextField), 'Half');
      await tester.pump();
      app.chat.draftCalls.clear();
      _toBackground(tester);
      expect(app.bridge.startedBeforePause, ['save Half']);
      await tester.pump();
      expect(app.chat.drafts['c-1'], 'Half');
      expect(app.chat.draftCalls, ['save Half'], reason: 'once');
    });

    testWidgets('DT-55 a chat that was left tries again too', (tester) async {
      final app = await _pumpApp(tester);
      tester.binding.handleAppLifecycleStateChanged(AppLifecycleState.resumed);
      app.chat.failures['saveDraft'] = const RelayFailure(
        RelayErrorCode.storage,
      );
      await _writeAndLeave(tester, 'Half');
      app.chat
        ..failures.clear()
        ..draftCalls.clear();
      _toBackground(tester);
      expect(app.bridge.startedBeforePause, ['leave Half']);
      await tester.pump();
      expect(app.chat.drafts['c-1'], 'Half');
    });
  });

  group('DT-57 unsent text of two chats when the account ends', () {
    Future<_App> twoTexts(WidgetTester tester) async {
      final app = await _pumpApp(tester);
      app.chat.setConversations([
        conversation(preview: null),
        conversation(id: 'c-2', peerHandle: 'bob', preview: null),
      ]);
      await tester.pumpAndSettle();
      await _writeAndLeave(tester, 'Secret plan');
      await tester.tap(find.text('@bob'));
      await tester.pumpAndSettle();
      await tester.enterText(find.byType(TextField), 'Another plan');
      await tester.pump();
      return app;
    }

    Future<void> expectGone(WidgetTester tester, _App app) async {
      expect(app.chat.draftCalls, isEmpty, reason: 'nothing is saved');
      expect(app.chat.drafts, isEmpty);
      for (final id in ['c-1', 'c-2']) {
        expect(app.container.read(composerProvider(id).exists), isFalse);
      }
    }

    testWidgets('by the user', (tester) async {
      final app = await twoTexts(tester);
      await _leaveChat(tester);
      await tester.tap(find.byType(RelayAvatarButton));
      await tester.pumpAndSettle();
      app.chat.draftCalls.clear();
      await tester.scrollUntilVisible(find.text('Sign out'), 100);
      await tester.tap(find.text('Sign out'));
      await tester.pumpAndSettle();
      expect(
        find.textContaining('Unsent text on this phone is removed.'),
        findsOneWidget,
      );
      await tester.tap(find.text('Sign out').last);
      await tester.pumpAndSettle();
      expect(find.byType(WelcomeScreen), findsOneWidget);
      await tester.pump(const Duration(minutes: 1));
      await expectGone(tester, app);
    });

    testWidgets('by the engine, inside a chat with a text not saved yet', (
      tester,
    ) async {
      final app = await twoTexts(tester);
      app.bridge.emit(EngineSessionEvent.rotated(sampleSession()));
      await tester.pump();
      app.chat.draftCalls.clear();
      // The page on its way out finds no account any more.
      app.chat.failures['openDraft'] = const RelayFailure(
        RelayErrorCode.notSignedIn,
      );
      app.forceSignOut();
      for (var frame = 0; frame < 60; frame += 1) {
        await tester.pump(const Duration(milliseconds: 16));
        expect(find.textContaining('could not be loaded'), findsNothing);
      }
      await tester.pumpAndSettle();
      expect(find.byType(WelcomeScreen), findsOneWidget);
      await tester.pump(const Duration(minutes: 1));
      app.chat.draftCalls.removeWhere((call) => call == 'open');
      await expectGone(tester, app);
    });

    // A call made while the engine is stopped may never be answered.
    for (final (name, start) in [
      ('save', (WidgetTester tester) => _leaveChat(tester)),
      ('send', (WidgetTester tester) => tester.tap(find.byTooltip('Send'))),
    ]) {
      testWidgets('while a $name is never answered: neither the sign-out nor '
          'the next account waits', (tester) async {
        final app = await _pumpApp(tester);
        await _openChat(tester);
        await tester.enterText(find.byType(TextField), 'Secret plan');
        await tester.pump();
        app.chat.draftGate = Completer<void>();
        app.chat.draftCalls.clear();
        await start(tester);
        await tester.pump();
        expect(app.chat.draftCalls, hasLength(1));

        await app.session.logout();
        await tester.pumpAndSettle();
        expect(find.byType(WelcomeScreen), findsOneWidget);
        // The closing page can still wait for the read of a new, empty box.
        final box = composerProvider('c-1');
        expect(
          app.container.read(box.exists) ? app.container.read(box).text : '',
          isEmpty,
        );

        app.chat.draftGate = null;
        await app.login();
        await tester.pumpAndSettle();
        await _openChat(tester);
        expect(_composerText(tester), isEmpty);
        await tester.enterText(find.byType(TextField), 'New');
        await tester.pump(const Duration(seconds: 1));
        await tester.pump();
        expect(app.chat.drafts, {'c-1': 'New'});
      });
    }
  });

  group('unsent text ends with the account (UX-30)', () {
    testWidgets('signing out removes it, also for the same user', (
      tester,
    ) async {
      final app = await _pumpApp(tester);
      await _writeAndLeave(tester, 'Secret plan');

      await app.session.logout();
      await tester.pumpAndSettle();
      expect(find.byType(WelcomeScreen), findsOneWidget);
      expect(app.holdsText, isFalse);

      await app.login();
      await tester.pumpAndSettle();
      await _openChat(tester);
      expect(_composerText(tester), isEmpty);
    });

    testWidgets('signing out and in again without a frame between removes it', (
      tester,
    ) async {
      final app = await _pumpApp(tester);
      await _writeAndLeave(tester, 'Secret plan');

      await app.session.logout();
      await app.login();
      await tester.pumpAndSettle();
      await _openChat(tester);

      expect(_composerText(tester), isEmpty);
    });

    testWidgets('a forced sign-out removes it', (tester) async {
      final app = await _pumpApp(tester);
      await _writeAndLeave(tester, 'Secret plan');

      app.bridge.emit(EngineSessionEvent.rotated(sampleSession()));
      await tester.pump();
      app.forceSignOut();
      await tester.pumpAndSettle();
      expect(find.byType(WelcomeScreen), findsOneWidget);
      expect(app.holdsText, isFalse);

      await app.login();
      await tester.pumpAndSettle();
      await _openChat(tester);
      expect(_composerText(tester), isEmpty);
    });

    testWidgets('a forced sign-out inside the chat removes it', (tester) async {
      final app = await _pumpApp(tester);
      await _openChat(tester);
      await tester.enterText(find.byType(TextField), 'Secret plan');
      await tester.pump();

      app.bridge.emit(EngineSessionEvent.rotated(sampleSession()));
      await tester.pump();
      app.forceSignOut();
      await tester.pumpAndSettle();
      expect(find.byType(WelcomeScreen), findsOneWidget);
      expect(app.holdsText, isFalse);
    });

    testWidgets('changing to another account removes it', (tester) async {
      final app = await _pumpApp(tester);
      await _writeAndLeave(tester, 'Secret plan');

      app.auth.loginResult = const StoredSession(
        userId: 'user-2',
        deviceId: 'device-2',
        sessionId: 'session-2',
        refreshToken: 'refresh-token-456',
        serverUrl: _server,
      );
      await app.login();
      await tester.pumpAndSettle();
      expect(
        app.container.read(sessionControllerProvider).identity?.userId,
        'user-2',
      );

      expect(app.holdsText, isFalse);
      await _openChat(tester);
      expect(_composerText(tester), isEmpty);
    });

    for (final (name, failure) in [
      ('succeeds', null),
      ('fails', const RelayFailure(RelayErrorCode.storage)),
    ]) {
      testWidgets('a send of the old session that $name late changes nothing', (
        tester,
      ) async {
        final app = await _pumpApp(tester);
        final gate = app.chat.sendGate = Completer<void>();
        if (failure != null) app.chat.failures['send'] = failure;
        await _openChat(tester);
        await tester.enterText(find.byType(TextField), 'Hello');
        await tester.pump();
        await tester.tap(find.byTooltip('Send'));
        await tester.pump();

        await app.session.logout();
        await app.login();
        await tester.pumpAndSettle();
        // No frame ran between the two sessions, so the chat is still open.
        expect(find.byType(ConversationScreen), findsOneWidget);
        expect(_composerText(tester), isEmpty);
        await tester.enterText(find.byType(TextField), 'Hello again');
        await tester.pump();
        gate.complete();
        await tester.pumpAndSettle();

        expect(_composerText(tester), 'Hello again');
        expect(find.byType(SnackBar), findsNothing);
      });
    }

    testWidgets('a renewed session of the same account keeps it', (
      tester,
    ) async {
      final app = await _pumpApp(tester);
      await _writeAndLeave(tester, 'Half a thought');

      app.bridge.emit(
        EngineSessionEvent.rotated(sampleSession(refreshToken: 'rotated-1')),
      );
      await tester.pumpAndSettle();
      expect(
        app.container.read(sessionControllerProvider).status,
        SessionStatus.signedIn,
      );
      await _openChat(tester);

      expect(_composerText(tester), 'Half a thought');
    });

    // Here the app is wired as in `main`, down to the engine's functions.
    for (final (name, next) in [
      ('signs out', null),
      ('changes the account', 'user-2'),
    ]) {
      testWidgets('a send still waiting for the engine when the user $name '
          'never reaches it', (tester) async {
        tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(
          const MethodChannel('plugins.flutter.io/path_provider'),
          (_) async => '/tmp/relay-chat-test',
        );
        const me = bridge_account.Me(
          userId: 'user-1',
          handle: 'me',
          email: 'me@example.com',
        );
        final engine = _ChatEngine()
          ..onRestore = (({required stored}) async => stored)
          ..onWhoami = (() async => throw const bridge.BridgeError(
            code: 'not_signed_in',
            message: '',
          ))
          ..onLogout = (({required sessionId}) async {})
          ..onLogin = (({required handle, required password}) async =>
              const bridge_account.StoredSession(
                userId: 'user-2',
                deviceId: 'device-2',
                sessionId: 'session-2',
                refreshToken: 'refresh-token-456',
              ))
          ..onMe = (() async => me)
          ..onMeCached = (() async => me)
          ..onChatOpenOutcome = () async => bridge_chat.ChatOpenOutcome(
            recovered: false,
            pendingRestored: BigInt.zero,
            pendingLost: BigInt.zero,
          );
        RustLib.initMock(api: engine);
        addTearDown(RustLib.dispose);
        final services = await bootstrap(
          sessionStore: FakeSessionStore()
            ..session = sampleSession()
            ..serverUrl = _server,
          bridge: FakeEngineBridge(),
          platform: 'android',
          deviceName: 'Relay Android',
        );
        addTearDown(services.engineService.dispose);
        final container = ProviderContainer.test(
          overrides: [
            ...services.app(const SizedBox.shrink()).overrides,
            databaseKeyStoreProvider.overrideWithValue(_KeyStore()),
          ],
        );
        await tester.pumpWidget(
          UncontrolledProviderScope(
            container: container,
            child: const RelayApp(),
          ),
        );
        await tester.pumpAndSettle();
        await _openChat(tester);
        await tester.enterText(find.byType(TextField), 'Secret plan');
        await tester.pump();

        final configured = engine.configureCalls;
        final gate = engine.configureGate = Completer<void>();
        engine.restart();
        await tester.pump();
        await tester.tap(find.byTooltip('Send'));
        await tester.pump(const Duration(seconds: 1));
        expect(engine.configureCalls, configured + 1);
        expect(container.read(composerProvider('c-1')).sending, isTrue);

        final session = container.read(sessionControllerProvider.notifier);
        if (next == null) {
          await session.logout();
        } else {
          await session.login(
            serverUrl: _server,
            handle: 'bob',
            password: 'password123',
          );
        }
        await tester.pump();
        gate.complete();
        await tester.pump(const Duration(seconds: 1));
        await tester.pumpAndSettle();

        expect(
          container.read(sessionControllerProvider).identity?.userId,
          next,
        );
        expect(engine.sent, isEmpty);
        expect(find.byType(SnackBar), findsNothing);
        if (next == null) {
          expect(find.byType(WelcomeScreen), findsOneWidget);
          expect(container.read(composerProvider('c-1').exists), isFalse);
        } else {
          expect(container.read(composerProvider('c-1')).text, isEmpty);
          expect(find.text('Secret plan'), findsNothing);
        }
      });
    }
  });
}
