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
import 'package:relay/bridge/generated/frb_generated.dart';
import 'package:relay/core/ui/components/relay_avatar_button.dart';
import 'package:relay/core/ui/components/relay_chat_row.dart';
import 'package:relay/features/auth/application/session_controller.dart';
import 'package:relay/features/auth/application/session_state.dart';
import 'package:relay/features/auth/presentation/screens/welcome_screen.dart';
import 'package:relay/features/chat/presentation/screens/chats_screen.dart';
import 'package:relay/services/engine/engine_service.dart';
import 'package:relay/services/secure_storage/database_key_store.dart';

import '../services/engine/engine_service_test.dart';
import '../support/chat_info_fakes.dart';
import '../support/fake_rust_lib_api.dart';
import '../support/fakes.dart';

const _server = 'http://127.0.0.1:8080';

class _KeyStore implements DatabaseKeyStore {
  @override
  Future<Uint8List> readOrCreate() async => Uint8List(32);

  @override
  Future<void> delete() async {}
}

/// The engine of two accounts that both hold the chat c-1: user-1 with alice
/// and a message that was not sent, user-2 with carol.
class _Engine extends FakeRustLibApi {
  _Engine() {
    onRestore = ({required stored}) async => stored;
    onWhoami = () async {
      final user = this.user;
      if (user == null) {
        throw const bridge.BridgeError(code: 'not_signed_in', message: '');
      }
      return bridge_account.Identity(
        userId: user,
        deviceId: 'device-$user',
        sessionId: 'session-$user',
      );
    };
    onLogin = ({required handle, required password}) async {
      user = 'user-2';
      return const bridge_account.StoredSession(
        userId: 'user-2',
        deviceId: 'device-user-2',
        sessionId: 'session-user-2',
        refreshToken: 'refresh-token-456',
      );
    };
    onLogout = () async => _ask('logout');
    onMe = () async => _me;
    onMeCached = () async => _me;
    onListDevices = () async => [
      _device('here', 'This phone', current: true),
      _device('other-$user', user == 'user-1' ? 'Old iPhone' : 'New tablet'),
    ];
    onRevokeDevice = ({required id}) async => _ask('revoke $id');
    onChatOpenOutcome = () async => bridge_chat.ChatOpenOutcome(
      recovered: false,
      pendingRestored: BigInt.zero,
      pendingLost: BigInt.zero,
    );
  }

  String? user = 'user-1';

  /// What the app asked for, and as which account. As in the engine, nothing
  /// happens without a session.
  final asked = <(String?, String)>[];

  void _ask(String what) {
    asked.add((user, what));
    if (user == null) {
      throw const bridge.BridgeError(code: 'not_signed_in', message: '');
    }
  }

  bridge_account.Me get _me => bridge_account.Me(
    userId: user ?? '',
    handle: user == 'user-1' ? 'anna' : 'bob',
    email: 'me@example.com',
  );

  static bridge_account.Device _device(
    String id,
    String name, {
    bool current = false,
  }) => bridge_account.Device(
    id: id,
    platform: 'android',
    name: name,
    createdAt: '2026-12-08T10:05:00Z',
    current: current,
  );

  bridge_chat.ChatSummary get _chat => bridge_chat.ChatSummary(
    id: 'c-1',
    peerUserId: 'user-9',
    peerHandle: user == 'user-1' ? 'alice' : 'carol',
    lastSequence: BigInt.zero,
    lastActivity: '2026-12-08T10:05:00Z',
    lastMessageKind: 'none',
    lastMessageState: 'none',
    unreadCount: 0,
    lastReadSequence: BigInt.zero,
    peerDeliveredSequence: BigInt.zero,
    peerReadSequence: BigInt.zero,
  );

  @override
  Future<void> crateApiChatChatConfigure({
    required String dataDir,
    required List<int> dbKey,
  }) async {}

  @override
  Future<List<bridge_chat.ChatSummary>> crateApiChatChatConversations() async =>
      [_chat];

  @override
  Future<bridge_chat.ChatSummary?> crateApiChatChatConversation({
    required String conversationId,
  }) async => _chat;

  @override
  Future<List<bridge_chat.ChatMessage>> crateApiChatChatMessages({
    required String conversationId,
    BigInt? before,
    required int limit,
  }) async => const [];

  @override
  Future<List<bridge_chat.PendingMessage>> crateApiChatChatPending({
    required String conversationId,
  }) async => [
    if (user == 'user-1')
      const bridge_chat.PendingMessage(
        clientMessageId: 'p-1',
        conversationId: 'c-1',
        body: 'Secret plan',
        createdAt: '2026-12-08T10:05:00Z',
        status: 'failed',
        lastError: 'network',
      ),
  ];

  @override
  Future<void> crateApiChatChatRetry({
    required String conversationId,
    required String clientMessageId,
  }) async => _ask('retry $clientMessageId');

  @override
  Future<void> crateApiChatChatDiscard({
    required String conversationId,
    required String clientMessageId,
  }) async => _ask('discard $clientMessageId');

  @override
  Future<void> crateApiChatChatRefreshConversations() async {}

  @override
  Stream<bridge_chat.ChatChangeEvent> crateApiChatChatChangesStream() =>
      StreamController<bridge_chat.ChatChangeEvent>.broadcast().stream;

  @override
  Stream<bridge_chat.ChatSyncState> crateApiChatChatStateStream() =>
      StreamController<bridge_chat.ChatSyncState>.broadcast().stream;
}

Future<void> _tap(WidgetTester tester, Finder finder) async {
  await tester.tap(finder);
  await tester.pumpAndSettle();
}

Future<void> _openMessageOptions(WidgetTester tester) async {
  await _tap(tester, find.text('@alice'));
  await _tap(tester, find.text('Not sent · Tap for options'));
}

Future<void> _openYou(WidgetTester tester) =>
    _tap(tester, find.byType(RelayAvatarButton));

/// Everything that asks something and holds data of an account: how to open
/// it, what it says, and the button that acts.
final _questions =
    <
      ({
        String name,
        Future<void> Function(WidgetTester tester) open,
        String title,
        String action,
      })
    >[
      (
        name: 'the options of a chat row',
        open: (tester) async {
          await tester.longPress(find.byType(RelayChatRow));
          await tester.pumpAndSettle();
        },
        title: '@alice',
        action: 'Copy username',
      ),
      (
        name: 'the options of a message',
        open: _openMessageOptions,
        title: 'Message',
        action: 'Try again',
      ),
      (
        name: 'the question before deleting a message',
        open: (tester) async {
          await _openMessageOptions(tester);
          await _tap(tester, find.text('Delete'));
        },
        title: 'Delete this message?',
        action: 'Delete',
      ),
      (
        name: 'the question before signing out a device',
        open: (tester) async {
          await _openYou(tester);
          await _tap(tester, find.text('Devices'));
          await _tap(tester, find.text('Sign out'));
        },
        title: 'Sign out Old iPhone?',
        action: 'Sign out',
      ),
      (
        name: 'the question before signing out',
        open: (tester) async {
          await _openYou(tester);
          await tester.ensureVisible(find.text('Sign out'));
          await _tap(tester, find.text('Sign out'));
        },
        title: 'Sign out of this device?',
        action: 'Sign out',
      ),
    ];

final Finder _overlay = find.byWidgetPredicate(
  (widget) => widget is BottomSheet || widget is AlertDialog,
);

Finder _inOverlay(String text) =>
    find.descendant(of: _overlay, matching: find.text(text));

void main() {
  // An account ends with a sign-out, and only Welcome leads to the next one.
  // So the router takes away every page of the old account, and with it what
  // was open on that page.
  group('a forced sign-out ends what the old account was asked:', () {
    for (final question in _questions) {
      for (final answered in [false, true]) {
        testWidgets('${question.name}, '
            '${answered ? 'answered in the last moment' : 'left open'}', (
          tester,
        ) async {
          final messenger = tester.binding.defaultBinaryMessenger
            ..setMockMethodCallHandler(
              const MethodChannel('plugins.flutter.io/path_provider'),
              (_) async => '/tmp/relay-chat-test',
            );
          addTearDown(
            () => messenger.setMockMethodCallHandler(
              const MethodChannel('plugins.flutter.io/path_provider'),
              null,
            ),
          );
          final copied = captureClipboard(tester);
          final engine = _Engine();
          RustLib.initMock(api: engine);
          addTearDown(RustLib.dispose);
          final engineBridge = FakeEngineBridge();
          final services = await bootstrap(
            sessionStore: FakeSessionStore()
              ..session = sampleSession()
              ..serverUrl = _server,
            bridge: engineBridge,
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
          SessionState session() => container.read(sessionControllerProvider);
          await tester.pumpWidget(
            UncontrolledProviderScope(
              container: container,
              child: const RelayApp(),
            ),
          );
          await tester.pumpAndSettle();
          expect(session().identity?.userId, 'user-1');

          await question.open(tester);
          expect(_inOverlay(question.title), findsOneWidget);
          expect(_inOverlay(question.action), findsOneWidget);
          expect(engine.asked, isEmpty);

          // The server ends the session.
          engineBridge.emit(EngineSessionEvent.rotated(sampleSession()));
          await tester.pump();
          engine.user = null;
          engineBridge.emit(const EngineSessionEvent.signedOut());
          await tester.idle();
          expect(session().status, SessionStatus.signedOut);
          expect(_inOverlay(question.action), findsOneWidget);
          if (answered) await tester.tap(_inOverlay(question.action));
          await tester.pumpAndSettle();

          expect(_overlay, findsNothing);
          expect(find.byType(WelcomeScreen), findsOneWidget);
          expect(find.textContaining('alice'), findsNothing);
          expect(find.textContaining('Old iPhone'), findsNothing);
          expect(tester.takeException(), isNull);

          final copiedBefore = copied.length;
          await _tap(tester, find.text('I already have an account'));
          await tester.enterText(find.byType(TextField).first, 'bob');
          await tester.enterText(find.byType(TextField).last, 'password123');
          await _tap(tester, find.text('Sign in').last);
          expect(session().identity?.userId, 'user-2');
          expect(find.byType(ChatsScreen), findsOneWidget);
          expect(find.text('@carol'), findsOneWidget);
          await _tap(tester, find.text('@carol'));
          await tester.pump(const Duration(seconds: 1));

          expect(_overlay, findsNothing);
          expect(session().status, SessionStatus.signedIn);
          expect(engine.asked.where((entry) => entry.$1 != null), isEmpty);
          if (!answered) {
            expect(engine.asked, isEmpty);
            expect(copied, isEmpty);
          }
          expect(copied, hasLength(copiedBefore));
          expect(find.textContaining('Secret plan'), findsNothing);
          expect(tester.takeException(), isNull);
        });
      }
    }
  });
}
