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
import 'package:relay/core/ui/components/relay_avatar_button.dart';
import 'package:relay/features/auth/application/session_controller.dart';
import 'package:relay/features/auth/application/session_state.dart';
import 'package:relay/features/auth/presentation/screens/welcome_screen.dart';
import 'package:relay/features/chat/presentation/screens/chats_screen.dart';
import 'package:relay/features/chat/presentation/screens/conversation_screen.dart';
import 'package:relay/features/chat/presentation/screens/saved_messages_screen.dart';
import 'package:relay/features/profile/presentation/screens/you_screen.dart';
import 'package:relay/services/engine/engine_service.dart';
import 'package:relay/services/secure_storage/database_key_store.dart';

import '../services/engine/engine_service_test.dart';
import '../support/fake_rust_lib_api.dart';
import '../support/fakes.dart';

const _notSignedIn = bridge.BridgeError(code: 'not_signed_in', message: '');

class _KeyStore implements DatabaseKeyStore {
  @override
  Future<Uint8List> readOrCreate() async => Uint8List(32);

  @override
  Future<void> delete() async {}
}

/// An engine that keeps saved messages like the real one: for the signed-in
/// session, announced as a change of the chat. Both users hold the chat c-1
/// with 80 messages, so the oldest are not in the first window of the page.
class _Engine extends FakeRustLibApi {
  _Engine() {
    onRestore = ({required stored}) async => stored;
    onWhoami = () async => bridge_account.Identity(
      userId: user ?? (throw _notSignedIn),
      deviceId: 'device-$user',
      sessionId: 'session-$user',
    );
    onLogin = ({required handle, required password}) async {
      user = 'user-2';
      return const bridge_account.StoredSession(
        userId: 'user-2',
        deviceId: 'device-2',
        sessionId: 'session-2',
        refreshToken: 'refresh-token-456',
      );
    };
    onMe = () async => _me;
    onMeCached = () async => _me;
    onChatOpenOutcome = () async => bridge_chat.ChatOpenOutcome(
      recovered: false,
      pendingRestored: BigInt.zero,
      pendingLost: BigInt.zero,
    );
    onDraftOpen = ({required conversationId}) async =>
        bridge_draft.OpenedDraft(ticket: BigInt.one, text: '', sendId: 's-1');
    onDraftSave = ({
      required conversationId,
      required ticket,
      required text,
      required leaving,
    }) async => bridge_draft.DraftSaveResult.saved;
  }

  String? user = 'user-1';

  static const length = 80;

  /// The saved ids of the session, newest first.
  final saved = <String>[];

  /// Ids of saved messages that are not on the phone.
  final missing = <String>{};

  /// Every call about saved messages with who was signed in, without reads.
  final asked = <(String?, String)>[];

  /// When set, one page of a load waits on it.
  Completer<void>? loadGate;

  /// When set, a read of the list waits on it with its answer.
  Completer<void>? listGate;

  final _changes = StreamController<bridge_chat.ChatChangeEvent>.broadcast();
  final _states = StreamController<bridge_chat.ChatSyncState>.broadcast();

  void _changed() => _changes.add(
    const bridge_chat.ChatChangeEvent(kind: 'messages', conversationId: 'c-1'),
  );

  bridge_account.Me get _me => bridge_account.Me(
    userId: user ?? '',
    handle: 'me',
    email: 'me@example.com',
  );

  static String text(int sequence) => 'Message number $sequence';

  static bridge_chat.ChatSummary get _chat => bridge_chat.ChatSummary(
    peerDeleted: false,
    id: 'c-1',
    peerUserId: 'user-9',
    peerHandle: 'alice',
    lastSequence: BigInt.from(length),
    lastActivity: '2026-12-08T10:05:00Z',
    lastMessageKind: 'peer',
    lastMessageState: 'none',
    unreadCount: 0,
    lastReadSequence: BigInt.from(length),
    peerDeliveredSequence: BigInt.zero,
    peerReadSequence: BigInt.zero,
  );

  /// Newest first, like the engine.
  List<bridge_chat.ChatMessageV2> get _messages => [
    for (var sequence = length; sequence > 0; sequence -= 1)
      bridge_chat.ChatMessageV2(
        id: 'm-$sequence',
        clientMessageId: 'client-$sequence',
        sequence: BigInt.from(sequence),
        senderIsSelf: false,
        body: text(sequence),
        createdAt: '2026-12-08T10:04:00Z',
        parked: false,
        saved: saved.contains('m-$sequence'),
      ),
  ];

  void _ask(String what) {
    asked.add((user, what));
    if (user == null) throw _notSignedIn;
  }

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
  Future<void> crateApiChatChatMarkRead({
    required String conversationId,
    required BigInt upToSequence,
  }) async {}

  @override
  Future<List<bridge_chat.ChatMessageV2>> crateApiChatChatMessagesV2({
    required String conversationId,
    BigInt? before,
    required int limit,
  }) async => _messages
      .where((message) => before == null || message.sequence < before)
      .take(limit)
      .toList();

  @override
  Future<List<bridge_chat.PendingMessage>> crateApiChatChatPending({
    required String conversationId,
  }) async => const [];

  @override
  Future<void> crateApiChatChatRefreshConversations() async {}

  @override
  Future<bridge_chat.SaveMessageOutcome> crateApiChatSaveMessage({
    required String conversationId,
    required String messageId,
  }) async {
    _ask('save $messageId');
    if (!saved.contains(messageId)) saved.insert(0, messageId);
    _changed();
    return bridge_chat.SaveMessageOutcome.saved;
  }

  @override
  Future<void> crateApiChatUnsaveMessage({required String messageId}) async {
    _ask('unsave $messageId');
    saved.remove(messageId);
    _changed();
  }

  @override
  Future<bridge_chat.SavedMessages> crateApiChatSavedMessages({
    String? conversationId,
    String? query,
  }) async {
    if (user == null) throw _notSignedIn;
    final answer = bridge_chat.SavedMessages(
      items: [
        for (final id in saved)
          if (!missing.contains(id))
            bridge_chat.SavedMessageItem(
              messageId: id,
              conversationId: 'c-1',
              peerName: 'alice',
              peerDeleted: false,
              senderIsMe: false,
              text: text(int.parse(id.substring(2))),
              sentAt: '2026-12-08T10:04:00Z',
              savedAt: '2026-12-09T10:04:00Z',
            ),
      ],
      unavailable: [
        for (final id in saved)
          if (missing.contains(id))
            bridge_chat.UnavailableSavedMessage(
              messageId: id,
              conversationId: 'c-1',
              savedAt: '2026-12-09T10:04:00Z',
            ),
      ],
    );
    await listGate?.future;
    return answer;
  }

  @override
  Future<bridge_chat.LoadSavedMessageOutcome> crateApiChatLoadSavedMessage({
    required String conversationId,
    required String messageId,
  }) async {
    _ask('load $messageId');
    await loadGate?.future;
    return bridge_chat.LoadSavedMessageOutcome.more;
  }

  @override
  Future<List<bridge_chat.ChatMessageV2>?> crateApiChatMessagesBackTo({
    required String conversationId,
    required String messageId,
  }) async {
    final oldest = int.parse(messageId.substring(2)) - 20;
    return _messages
        .where((message) => message.sequence.toInt() >= oldest)
        .toList();
  }

  @override
  Stream<bridge_chat.ChatChangeEvent> crateApiChatChatChangesStream() =>
      _changes.stream;

  @override
  Stream<bridge_chat.ChatSyncState> crateApiChatChatStateStream() async* {
    yield const bridge_chat.ChatSyncState(state: 'live');
    yield* _states.stream;
  }
}

/// The whole app, wired as in `main`, with only the engine, the storage and
/// the platform behind it replaced. user-1 is signed in.
class _World {
  _World(this.tester);

  final WidgetTester tester;
  final engine = _Engine();
  final engineBridge = FakeEngineBridge();
  late final ProviderContainer container;

  SessionState get session => container.read(sessionControllerProvider);

  Future<void> start() async {
    const paths = MethodChannel('plugins.flutter.io/path_provider');
    final messenger = tester.binding.defaultBinaryMessenger
      ..setMockMethodCallHandler(paths, (_) async => '/tmp/relay-saved-test');
    addTearDown(() => messenger.setMockMethodCallHandler(paths, null));
    RustLib.initMock(api: engine);
    addTearDown(RustLib.dispose);
    final services = await bootstrap(
      sessionStore: FakeSessionStore()
        ..session = sampleSession()
        ..serverUrl = 'http://127.0.0.1:8080',
      bridge: engineBridge,
      platform: 'android',
      deviceName: 'Relay Android',
    );
    addTearDown(services.engineService.dispose);
    container = ProviderContainer.test(
      overrides: [
        ...services.app(const SizedBox.shrink()).overrides,
        databaseKeyStoreProvider.overrideWithValue(_KeyStore()),
      ],
    );
    await tester.pumpWidget(
      UncontrolledProviderScope(container: container, child: const RelayApp()),
    );
    await tester.pumpAndSettle();
    expect(find.byType(ChatsScreen), findsOneWidget);
  }

  Future<void> tap(Finder finder) async {
    await tester.tap(finder);
    await settle();
  }

  /// A change is read again at most once in 200 ms.
  Future<void> settle() async {
    await tester.pumpAndSettle();
    await tester.pump(const Duration(milliseconds: 200));
    await tester.pumpAndSettle();
  }

  Future<void> openSaved() async {
    await tap(find.byType(RelayAvatarButton));
    expect(find.byType(YouScreen), findsOneWidget);
    await tester.ensureVisible(find.text('Saved messages'));
    await tap(find.text('Saved messages'));
    expect(find.byType(SavedMessagesScreen), findsOneWidget);
  }

  /// The server ends the session.
  Future<void> forceSignOut() async {
    engineBridge.emit(EngineSessionEvent.rotated(sampleSession()));
    await tester.pump();
    engine
      ..user = null
      ..saved.clear();
    engineBridge.emit(const EngineSessionEvent.signedOut());
    await settle();
    expect(session.status, SessionStatus.signedOut);
    expect(find.byType(WelcomeScreen), findsOneWidget);
  }

  Future<void> signInNext() async {
    await tap(find.text('I already have an account'));
    await tester.enterText(find.byType(TextField).first, 'bob');
    await tester.enterText(find.byType(TextField).last, 'password123');
    await tap(find.text('Sign in').last);
    expect(session.identity?.userId, 'user-2');
  }
}

final _bookmark = find.byIcon(Icons.bookmark_rounded);
final _highlight = find.byKey(const ValueKey('saved-message-highlight'));

void main() {
  testWidgets('a message is saved, found under You, opened, removed and '
      'brought back', (tester) async {
    final world = _World(tester);
    await world.start();

    // An old message, which only scrolling reaches.
    final target = find.text(_Engine.text(12));
    await world.tap(find.text('@alice'));
    await tester.scrollUntilVisible(
      target,
      300,
      scrollable: find.byType(Scrollable).first,
      maxScrolls: 200,
    );
    await world.settle();
    await tester.ensureVisible(target);
    await world.settle();
    expect(_bookmark, findsNothing);
    await tester.longPress(target);
    await tester.pumpAndSettle();
    expect(find.text('Only you see it'), findsOneWidget);
    await tester.tap(find.text('Save'));
    await world.settle();
    expect(world.engine.asked, [('user-1', 'save m-12')]);
    expect(find.text('Saved'), findsOneWidget);
    expect(_bookmark, findsOneWidget, reason: 'the mark beside the time');

    await world.tap(find.byTooltip('Back'));
    await world.openSaved();
    expect(target, findsOneWidget);
    expect(find.byTooltip('Remove from saved'), findsOneWidget);

    // The chat opens at the message, not at its end.
    await tester.tap(target);
    await tester.pump();
    for (var frame = 0; frame < 60 && !tester.any(_highlight); frame += 1) {
      await tester.pump(const Duration(milliseconds: 16));
    }
    expect(find.byType(ConversationScreen), findsOneWidget);
    expect(find.descendant(of: _highlight, matching: target), findsOneWidget);
    await tester.pumpAndSettle();
    expect(target.hitTestable(), findsOneWidget);
    expect(find.text(_Engine.text(_Engine.length)), findsNothing);
    await tester.pump(const Duration(seconds: 2));
    expect(_highlight, findsNothing);

    await world.tap(find.byTooltip('Back'));
    expect(find.byType(SavedMessagesScreen), findsOneWidget);
    await world.tap(find.byTooltip('Remove from saved'));
    expect(target, findsNothing);
    expect(
      find.text('Hold a message and tap Save to find it here.'),
      findsOneWidget,
    );
    expect(world.engine.saved, isEmpty);
    await world.tap(find.text('Undo'));
    expect(target, findsOneWidget);
    expect(world.engine.saved, ['m-12']);
    expect(world.engine.asked.map((entry) => entry.$2), [
      'save m-12',
      'unsave m-12',
      'save m-12',
    ]);
    expect(tester.takeException(), isNull);
  });

  testWidgets('signing out with the Saved page open leaves nothing for the '
      'next account', (tester) async {
    final world = _World(tester);
    world.engine
      ..saved.addAll(['m-12', 'm-3'])
      ..missing.add('m-3')
      ..loadGate = Completer<void>();
    await world.start();
    await world.openSaved();
    expect(find.text(_Engine.text(12)), findsOneWidget);
    await tester.tap(find.text('Load'));
    await tester.pump();
    expect(world.engine.asked, [('user-1', 'load m-3')]);
    // One more read of the list is under way when the session ends.
    final list = world.engine.listGate = Completer<void>();
    world.engine._changed();
    await tester.pump(const Duration(milliseconds: 200));

    await world.forceSignOut();
    expect(find.textContaining('Message number'), findsNothing);
    world.engine.listGate = null;
    await world.signInNext();
    await world.openSaved();
    expect(
      find.text('Hold a message and tap Save to find it here.'),
      findsOneWidget,
    );

    // What the old account asked for is answered only now.
    list.complete();
    world.engine.loadGate!.complete();
    await world.settle();
    expect(find.textContaining('Message number'), findsNothing);
    expect(find.byType(SnackBar), findsNothing);
    expect(world.engine.asked, [
      ('user-1', 'load m-3'),
    ], reason: 'the load stops between two pages');
    expect(tester.takeException(), isNull);
  });
}
