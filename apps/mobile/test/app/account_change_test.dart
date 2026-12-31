import 'dart:async';
import 'dart:io';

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
import 'package:relay/core/ui/components/relay_chat_row.dart';
import 'package:relay/features/auth/application/session_controller.dart';
import 'package:relay/features/auth/application/session_state.dart';
import 'package:relay/features/auth/presentation/screens/welcome_screen.dart';
import 'package:relay/features/chat/presentation/screens/chats_screen.dart';
import 'package:relay/services/engine/engine_service.dart';
import 'package:relay/services/secure_storage/database_key_store.dart';
import 'package:relay/services/secure_storage/session_store.dart';

import '../services/engine/engine_service_test.dart';
import '../support/fake_rust_lib_api.dart';
import '../support/fakes.dart';

const _server = 'http://127.0.0.1:8080';

class _KeyStore implements DatabaseKeyStore {
  @override
  Future<Uint8List> readOrCreate() async => Uint8List(32);

  @override
  Future<void> delete() async {}
}

/// A step that waits until the test lets it go on.
class _Gate {
  final _open = Completer<void>();

  /// Whether something waits here, or has.
  bool entered = false;

  Future<void> pass() {
    entered = true;
    return _open.future;
  }

  void open() => _open.complete();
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
        sessionId: _sessionId,
      );
    };
    onLogin = ({required handle, required password}) async {
      final next = user = handle == 'anna' ? 'user-1' : 'user-2';
      _sessionId = 'session-$next-again';
      return bridge_account.StoredSession(
        userId: next,
        deviceId: 'device-$next',
        sessionId: _sessionId,
        refreshToken: 'refresh-token-456',
      );
    };
    onLogout = ({required sessionId}) async {
      _ask('logout');
      await _late(logoutGate);
      if (user != null && sessionId != _sessionId) {
        throw const bridge.BridgeError(code: 'not_signed_in', message: '');
      }
      drafts.remove(_sessionId);
      user = null;
    };
    onDeleteAccount = ({required password}) async {
      drafts.remove(_sessionId);
      user = null;
      return bridge_account.AccountDeletionResult.deleted;
    };
    onDraftOpen = ({required conversationId}) async => bridge_draft.OpenedDraft(
      ticket: BigInt.one,
      text: drafts[_sessionId] ?? '',
      sendId: 's-1',
    );
    onDraftSave =
        ({
          required conversationId,
          required ticket,
          required text,
          required leaving,
        }) async {
          if (user == null) return bridge_draft.DraftSaveResult.sessionEnded;
          drafts[_sessionId] = text;
          if (leaving) changeConversations();
          return bridge_draft.DraftSaveResult.saved;
        };
    onMe = () async => _me;
    onMeCached = () async => _me;
    onListDevices = () async {
      deviceLists.add(user);
      return [
        _device('here', 'This phone', current: true),
        _device('other-$user', user == 'user-1' ? 'Old iPhone' : 'New tablet'),
      ];
    };
    onRevokeDevice = ({required id}) async {
      _ask('revoke $id');
      await _late(revokeGate);
    };
    onChatSetBlocked =
        ({required userId, conversationId, required blocked}) async {
          _ask(blocked ? 'block $userId' : 'unblock $userId');
          await _late(blockGate);
          if (blockError case final error?) throw error;
        };
    onChatReport = ({required conversationId, required reason}) async {
      _ask('report $conversationId ${reason.name}');
      await _late(reportGate);
      return const bridge_chat.ChatReportResult(
        status: bridge_chat.ChatReportStatus.sent,
        blocked: true,
      );
    };
    onChatOpenOutcome = () async {
      _finishReset();
      final broken = _isBroken;
      outcomes += 1;
      await _late(outcomeGate);
      if (broken) throw _corrupt;
      return bridge_chat.ChatOpenOutcome(
        recovered: false,
        pendingRestored: BigInt.zero,
        pendingLost: BigInt.zero,
      );
    };
  }

  /// Thrown instead of an answer to a block.
  bridge.BridgeError? blockError;

  /// How often the app asked how the local data opened.
  int outcomes = 0;

  String? _dataDir;

  /// As the engine does when it opens the local data: a marker next to the
  /// database asks for its deletion.
  void _finishReset() {
    final database = File('$_dataDir/relay-$user.db');
    final marker = File('${database.path}.reset');
    if (!marker.existsSync()) return;
    if (database.existsSync()) database.deleteSync();
    marker.deleteSync();
    broken = false;
  }

  /// Whether the local data of user-1 is damaged.
  bool broken = false;
  bool get _isBroken => broken && user == 'user-1';
  static const _corrupt = bridge.BridgeError(
    code: 'storage_corrupt',
    message: '',
  );

  /// When set, that answer for user-1 waits for it.
  _Gate? configureGate;
  _Gate? outcomeGate;
  _Gate? revokeGate;
  _Gate? logoutGate;
  _Gate? chatGate;
  _Gate? blockGate;
  _Gate? reportGate;

  /// When set, the list waits for it, whoever is signed in.
  _Gate? listGate;

  Future<void> _late(_Gate? gate) async {
    if (user == 'user-1') await gate?.pass();
  }

  var _states = StreamController<bridge_chat.ChatSyncState>.broadcast();

  /// Ends the state stream as a restart does, so the app configures it again.
  void restart() {
    final old = _states;
    _states = StreamController<bridge_chat.ChatSyncState>.broadcast();
    unawaited(old.close());
  }

  String? user = 'user-1';
  String _sessionId = 'session-1';

  /// The unsent text of c-1, by the session that wrote it.
  final drafts = <String, String>{};

  /// What the chat partner of user-1 is called.
  String alice = 'alice';

  /// Who had the chat read, one entry for each read.
  final chatReads = <String?>[];

  final _changes = StreamController<bridge_chat.ChatChangeEvent>.broadcast();

  void changeConversations() =>
      _changes.add(const bridge_chat.ChatChangeEvent(kind: 'conversations'));

  /// What the app asked for, and as which account. As in the engine, nothing
  /// happens without a session.
  final asked = <(String?, String)>[];

  /// Who had their devices listed.
  final deviceLists = <String?>[];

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
    peerDeleted: false,
    id: 'c-1',
    peerUserId: 'user-9',
    peerHandle: user == 'user-1' ? alice : 'carol',
    contactState: const bridge_chat.ChatContactState(
      blockedByMe: false,
      endedByMe: false,
      canBlock: true,
      canReport: true,
    ),
    lastSequence: BigInt.zero,
    lastActivity: '2026-12-08T10:05:00Z',
    lastMessageKind: 'none',
    lastMessageState: 'none',
    unreadCount: 0,
    lastReadSequence: BigInt.zero,
    peerDeliveredSequence: BigInt.zero,
    peerReadSequence: BigInt.zero,
    draftPreview: user == null ? null : drafts[_sessionId],
  );

  @override
  Future<void> crateApiChatChatConfigure({
    required String dataDir,
    required List<int> dbKey,
  }) {
    _dataDir = dataDir;
    return _late(configureGate);
  }

  @override
  Future<List<bridge_chat.ChatSummary>> crateApiChatChatConversations() async {
    if (_isBroken) throw _corrupt;
    final chats = [_chat];
    await listGate?.pass();
    return chats;
  }

  @override
  Future<bridge_chat.ChatSummary?> crateApiChatChatConversation({
    required String conversationId,
  }) async {
    chatReads.add(user);
    if (user == null) {
      throw const bridge.BridgeError(code: 'not_signed_in', message: '');
    }
    final chat = _chat;
    await _late(chatGate);
    return chat;
  }

  @override
  Future<List<bridge_chat.ChatMessageV2>> crateApiChatChatMessagesV2({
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
      _changes.stream;

  @override
  Stream<bridge_chat.ChatSyncState> crateApiChatChatStateStream() =>
      _states.stream;
}

Future<void> _tap(WidgetTester tester, Finder finder) async {
  await tester.tap(finder);
  await tester.pumpAndSettle();
}

Future<void> _openMessageOptions(WidgetTester tester) async {
  await _tap(tester, find.text('@alice'));
  await _tap(tester, find.text('Not sent · Tap for options'));
}

Future<void> _openBlock(WidgetTester tester) async {
  await _tap(tester, find.text('@alice'));
  await _tap(tester, find.byTooltip('More chat options'));
  await _tap(tester, find.text('Block'));
}

Future<void> _openReasons(WidgetTester tester) async {
  await _tap(tester, find.text('@alice'));
  await _tap(tester, find.byTooltip('More chat options'));
  await _tap(tester, find.text('Report this person'));
  await _tap(tester, find.text('Threats'));
}

Future<void> _openYou(WidgetTester tester) =>
    _tap(tester, find.byType(RelayAvatarButton));

/// Storage with steps that can take long. Like the storage of a phone it works
/// in order: a read answers with what was stored when it was asked.
class _Store extends FakeSessionStore {
  _Gate? readGate;
  _Gate? clearGate;

  @override
  Future<StoredSession?> readSession() async {
    final stored = session;
    await readGate?.pass();
    return stored;
  }

  @override
  Future<void> clearSession() async {
    await clearGate?.pass();
    await super.clearSession();
  }
}

/// The whole app, wired as in `main`, with only the engine, the storage and
/// the platform behind it replaced. user-1 is signed in.
class _World {
  _World(this.tester);

  final WidgetTester tester;
  final engine = _Engine();
  final engineBridge = FakeEngineBridge();
  final store = _Store()
    ..session = sampleSession()
    ..serverUrl = _server;
  final files = Directory.systemTemp.createTempSync('relay-account-change');

  /// What was sent to the clipboard, from the moment it was sent. Only the
  /// answer of the phone waits for [clipboardGate].
  final copied = <String>[];
  _Gate? clipboardGate;
  late final ProviderContainer container;

  static const _users = ['user-1', 'user-2'];

  /// Stands for the local data of [user]; it holds the name of its owner.
  File _database(String user) => File('${files.path}/relay-$user.db');

  SessionState get session => container.read(sessionControllerProvider);

  Future<void> start() async {
    for (final user in _users) {
      _database(user).writeAsStringSync(user);
    }
    addTearDown(() => files.deleteSync(recursive: true));
    const paths = MethodChannel('plugins.flutter.io/path_provider');
    final messenger = tester.binding.defaultBinaryMessenger
      ..setMockMethodCallHandler(paths, (_) async => files.path);
    addTearDown(() => messenger.setMockMethodCallHandler(paths, null));
    messenger.setMockMethodCallHandler(SystemChannels.platform, (call) async {
      if (call.method != 'Clipboard.setData') return null;
      copied.add((call.arguments as Map)['text'] as String);
      await clipboardGate?.pass();
      return null;
    });
    addTearDown(
      () => messenger.setMockMethodCallHandler(SystemChannels.platform, null),
    );
    RustLib.initMock(api: engine);
    addTearDown(RustLib.dispose);
    final services = await bootstrap(
      sessionStore: store,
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
    await tester.pump();
    await letRealWorkRun();
    await tester.pumpAndSettle();
    expect(session.identity?.userId, 'user-1');
  }

  /// Files, and streams that end with an error, need more than the test clock.
  Future<void> letRealWorkRun() => tester.runAsync(
    () => Future<void>.delayed(const Duration(milliseconds: 20)),
  );

  Future<void> open(_Question question) async {
    await question.open(tester);
    expect(_inOverlay(question.title), findsOneWidget);
    expect(_inOverlay(question.action), findsOneWidget);
    expect(engine.asked, isEmpty);
  }

  /// The server ends the session; no frame has run since.
  Future<void> forceSignOut() async {
    engineBridge.emit(EngineSessionEvent.rotated(sampleSession()));
    await tester.pump();
    engine.user = null;
    engineBridge.emit(const EngineSessionEvent.signedOut());
    await tester.idle();
    expect(session.status, SessionStatus.signedOut);
  }

  Future<void> expectNothingLeft() async {
    await tester.pumpAndSettle();
    expect(_overlay, findsNothing);
    expect(find.byType(WelcomeScreen), findsOneWidget);
    expect(find.textContaining('alice'), findsNothing);
    expect(find.textContaining('Old iPhone'), findsNothing);
    expect(tester.takeException(), isNull);
  }

  /// user-2, or whoever [handle] is, fills in the sign-in screen and sends it.
  Future<void> submitNext([String handle = 'bob']) async {
    await _tap(tester, find.text('I already have an account'));
    await tester.enterText(find.byType(TextField).first, handle);
    await tester.enterText(find.byType(TextField).last, 'password123');
    await tester.tap(find.text('Sign in').last);
  }

  /// user-2 is signed in and opens the chat.
  Future<void> openNext() async {
    await tester.pumpAndSettle();
    expect(session.identity?.userId, 'user-2');
    expect(find.byType(ChatsScreen), findsOneWidget);
    await _tap(tester, find.text('@carol'));
  }

  /// Nothing the old account was asked acts for user-2 or shows up there.
  Future<void> expectNextUntouched() async {
    for (var turn = 0; turn < 3; turn += 1) {
      await tester.pump(const Duration(seconds: 1));
      await letRealWorkRun();
    }
    await tester.pumpAndSettle();
    expect(engine.asked.where((entry) => entry.$1 == 'user-2'), isEmpty);
    expect(engine.deviceLists, isNot(contains('user-2')));
    expect(session.status, SessionStatus.signedIn);
    expect(session.identity?.userId, 'user-2');
    expect(store.session?.userId, 'user-2');
    expect(files.listSync(), hasLength(_users.length));
    for (final user in _users) {
      expect(_database(user).readAsStringSync(), user);
    }
    expect(_overlay, findsNothing);
    expect(find.byType(SnackBar), findsNothing);
    expect(find.text('@carol'), findsOneWidget);
    expect(find.textContaining('alice'), findsNothing);
    expect(find.textContaining('Secret plan'), findsNothing);
    expect(tester.takeException(), isNull);
  }
}

/// Something that asks the user and holds data of an account: how to open it,
/// what it says, and the button that acts.
class _Question {
  const _Question(
    this.name, {
    required this.open,
    required this.title,
    required this.action,
    this.hold,
    this.broken = false,
  });

  final String name;
  final Future<void> Function(WidgetTester tester) open;
  final String title;
  final String action;

  /// Lets what follows the answer wait for the gate.
  final void Function(_World world, _Gate gate)? hold;

  /// Asked only while the local data is damaged.
  final bool broken;
}

void _holdClipboard(_World world, _Gate gate) => world.clipboardGate = gate;

/// The chat has to be configured again before the engine gets the call.
void _holdChat(_World world, _Gate gate) => world.engine
  ..configureGate = gate
  ..restart();

final _signOut = _Question(
  'the question before signing out',
  open: (tester) async {
    await _openYou(tester);
    await tester.ensureVisible(find.text('Sign out'));
    await _tap(tester, find.text('Sign out'));
  },
  title: 'Sign out of this device?',
  action: 'Sign out',
);

final _questions = [
  _Question(
    'the options of a chat row',
    open: (tester) async {
      await tester.longPress(find.byType(RelayChatRow));
      await tester.pumpAndSettle();
    },
    title: '@alice',
    action: 'Copy username',
    hold: _holdClipboard,
  ),
  _Question(
    'the options of a chat',
    open: (tester) async {
      await _tap(tester, find.text('@alice'));
      await _tap(tester, find.byTooltip('More chat options'));
    },
    title: 'Chat options',
    action: 'Copy username',
    hold: _holdClipboard,
  ),
  const _Question(
    'the options of a message',
    open: _openMessageOptions,
    title: 'Message',
    action: 'Try again',
    hold: _holdChat,
  ),
  _Question(
    'the question before deleting a message',
    open: (tester) async {
      await _openMessageOptions(tester);
      await _tap(tester, find.text('Delete'));
    },
    title: 'Delete this message?',
    action: 'Delete',
    hold: _holdChat,
  ),
  _Question(
    'the question before blocking someone',
    open: _openBlock,
    title: 'Block @alice?',
    action: 'Block',
    hold: (world, gate) => world.engine.blockGate = gate,
  ),
  const _Question(
    'the reasons for a report',
    open: _openReasons,
    title: 'Why do you report this person?',
    action: 'Continue',
  ),
  _Question(
    'the question before a report',
    open: (tester) async {
      await _openReasons(tester);
      await _tap(tester, find.text('Continue'));
    },
    title: 'Report and block this person?',
    action: 'Report and block',
    hold: (world, gate) => world.engine.reportGate = gate,
  ),
  _Question(
    'the question before signing out a device',
    open: (tester) async {
      await _openYou(tester);
      await _tap(tester, find.text('Devices'));
      await _tap(tester, find.text('Sign out'));
    },
    title: 'Sign out Old iPhone?',
    action: 'Sign out',
    hold: (world, gate) => world.engine.revokeGate = gate,
  ),
  _Question(
    'the question before resetting local data',
    open: (tester) async {
      await tester.ensureVisible(find.text('Reset local data on this device'));
      await _tap(tester, find.text('Reset local data on this device'));
    },
    title: 'Reset local data on this device',
    action: 'Reset',
    hold: (world, gate) => world.engine.outcomeGate = gate,
    broken: true,
  ),
  _signOut,
];

final Finder _overlay = find.byWidgetPredicate(
  (widget) => widget is BottomSheet || widget is AlertDialog,
);

Finder _inOverlay(String text) =>
    find.descendant(of: _overlay, matching: find.text(text));

void main() {
  // Tested here: the server ends the session while a sheet or dialog is open,
  // and then another user signs in. The router keeps a signed-in user away from
  // the sign-in and restore screens; that is not tested here.
  group('a forced sign-out ends what the old account was asked:', () {
    for (final question in _questions) {
      for (final answered in [false, true]) {
        testWidgets('${question.name}, '
            '${answered ? 'answered in the last moment' : 'left open'}', (
          tester,
        ) async {
          final world = _World(tester)..engine.broken = question.broken;
          await world.start();
          await world.open(question);
          await world.forceSignOut();
          expect(_inOverlay(question.action), findsOneWidget);
          if (answered) await tester.tap(_inOverlay(question.action));
          await world.expectNothingLeft();
          if (!answered) {
            expect(world.engine.asked, isEmpty);
            expect(world.copied, isEmpty);
          }
          final copied = world.copied.length;

          await world.submitNext();
          await world.openNext();
          await world.expectNextUntouched();
          expect(world.copied, hasLength(copied));
        });
      }

      if (question.hold case final hold?) {
        testWidgets('${question.name}, answered before, but what follows is '
            'only done after the next sign-in', (tester) async {
          final gate = _Gate();
          final world = _World(tester)..engine.broken = question.broken;
          await world.start();
          await world.open(question);
          hold(world, gate);
          await tester.pump();
          expect(gate.entered, isFalse);
          await tester.tap(_inOverlay(question.action));
          // No time passes, so it is the answer that waits and nothing the app
          // does by itself after a while.
          await tester.pump();
          expect(gate.entered, isTrue);
          for (var frame = 0; frame < 5; frame += 1) {
            await tester.pump(const Duration(milliseconds: 100));
          }
          final asked = [...world.engine.asked];
          final copied = [...world.copied];
          expect(copied, question.action == 'Copy username' ? ['alice'] : []);
          await world.forceSignOut();
          await world.expectNothingLeft();
          await world.submitNext();
          await world.openNext();
          expect(world.copied, copied);
          final outcomes = world.engine.outcomes;

          gate.open();
          await world.expectNextUntouched();
          expect(world.engine.asked, asked);
          expect(world.copied, copied);
          expect(world.engine.outcomes, outcomes);
        });
      }
    }

    // A sign-out asks storage before it asks the engine.
    testWidgets('${_signOut.name}, answered in the last moment, but storage '
        'only answers after the next sign-in', (tester) async {
      final gate = _Gate();
      final world = _World(tester);
      await world.start();
      await world.open(_signOut);
      await world.forceSignOut();
      world.store.readGate = gate;
      await tester.tap(_inOverlay(_signOut.action));
      await tester.idle();
      expect(gate.entered, isTrue);
      world.store.readGate = null;
      await world.expectNothingLeft();
      await world.submitNext();
      await world.openNext();

      gate.open();
      await world.expectNextUntouched();
      expect(world.engine.asked, isEmpty);
    });
  });

  testWidgets('a sign-out that clears storage late does not take the session '
      'of the next user', (tester) async {
    final gate = _Gate();
    final world = _World(tester);
    await world.start();
    await world.open(_signOut);
    world.store.clearGate = gate;
    await tester.tap(_inOverlay(_signOut.action));
    await world.expectNothingLeft();
    expect(gate.entered, isTrue);
    await world.submitNext();
    await tester.pump(const Duration(seconds: 1));
    expect(world.session.status, SessionStatus.signedOut);

    gate.open();
    await world.openNext();
    await world.expectNextUntouched();
    expect(world.engine.asked, [('user-1', 'logout')]);
  });

  testWidgets('a sign-out still on its way to the engine leaves the session of '
      'the next user alone', (tester) async {
    final world = _World(tester);
    await world.start();
    final gate = world.engine.logoutGate = _Gate();
    final controller = world.container.read(sessionControllerProvider.notifier);
    final signedOut = controller.logout();
    await tester.pumpAndSettle();
    expect(gate.entered, isTrue);

    // The session ends for another reason, and the next one begins.
    world.engine.user = null;
    final signedIn = controller.login(
      serverUrl: _server,
      handle: 'bob',
      password: 'password123',
    );
    await tester.pumpAndSettle();
    expect(await signedIn, isTrue);

    gate.open();
    await signedOut;
    expect(world.engine.user, 'user-2');
    expect(world.session.status, SessionStatus.signedIn);
    expect(world.session.identity?.userId, 'user-2');
  });

  // Both accounts hold the chat c-1, so a wait that outlived the session would
  // show in the chat of the next user, or its message on the way there.
  group('a block that waits for its confirmation ends with the session:', () {
    const text = 'Waiting for confirmation';
    const lost = bridge.BridgeError(code: 'network', message: '');
    const refused = bridge.BridgeError(code: 'not_found', message: '');

    for (final (name, error, held) in [
      ('confirmed, no summary yet', null, false),
      ('its answer was lost', lost, false),
      ('refused only after the sign-out', refused, true),
      ('its answer is lost only after the sign-out', lost, true),
    ]) {
      for (final left in [false, true]) {
        testWidgets('$name${left ? ', and the chat was left before' : ''}', (
          tester,
        ) async {
          final world = _World(tester);
          final gate = _Gate();
          world.engine
            ..blockError = error
            ..blockGate = held ? gate : null;
          await world.start();
          await _openBlock(tester);
          await tester.tap(_inOverlay('Block'));
          await tester.pump();
          await tester.pump(const Duration(seconds: 1));
          expect(find.text(text), findsOneWidget);
          expect(world.engine.asked, [('user-1', 'block user-9')]);

          if (left) {
            // Nothing on screen follows the block now.
            await tester.pageBack();
            for (var frame = 0; frame < 10; frame += 1) {
              await tester.pump(const Duration(milliseconds: 100));
            }
            expect(find.byType(ChatsScreen), findsOneWidget);
            expect(find.text(text), findsNothing);
          }

          await world.forceSignOut();
          await world.expectNothingLeft();
          if (held) gate.open();
          await tester.pump();
          await tester.pump(const Duration(milliseconds: 100));
          expect(find.byType(SnackBar), findsNothing);
          await world.submitNext();
          await world.openNext();
          expect(find.text(text), findsNothing);
          for (var second = 0; second < 12; second += 1) {
            await tester.pump(const Duration(seconds: 1));
            expect(find.byType(SnackBar), findsNothing);
          }
          expect(find.text(text), findsNothing);
          expect(world.engine.asked, hasLength(1));
          expect(tester.takeException(), isNull);
        });
      }
    }
  });

  // The engine deletes the drafts before it ends the session, so a sign-out can
  // take a moment. Chat info follows the stored chat, and only that long.
  testWidgets('chat info follows the chat while a sign-out waits for the '
      'engine, and nothing of it reaches the next user', (tester) async {
    final world = _World(tester);
    final engine = world.engine;
    await world.start();
    await _tap(tester, find.text('@alice'));
    await _tap(tester, find.text('@alice'));
    expect(find.text('Copy username'), findsOneWidget);

    final logout = engine.logoutGate = _Gate();
    final signedOut = world.container
        .read(sessionControllerProvider.notifier)
        .logout();
    await tester.pumpAndSettle();
    expect(logout.entered, isTrue);
    engine
      ..alice = 'alice_new'
      ..changeConversations();
    await tester.pumpAndSettle();
    expect(find.text('@alice_new'), findsOneWidget);

    // One read is under way and one waits when the session ends.
    final late = engine.chatGate = _Gate();
    engine.changeConversations();
    await tester.pumpAndSettle();
    expect(late.entered, isTrue);
    engine.changeConversations();
    await tester.pumpAndSettle();
    final reads = [...engine.chatReads];
    expect(reads.toSet(), {'user-1'});
    logout.open();
    await signedOut;
    await world.expectNothingLeft();
    // The page asks once more before it goes, with nobody signed in.
    expect(engine.chatReads, [...reads, null]);
    engine.changeConversations();
    await tester.pumpAndSettle();
    expect(engine.chatReads, [...reads, null]);

    await world.submitNext();
    await world.openNext();
    // The late answer starts the read that waited behind it no more.
    final before = [...engine.chatReads];
    late.open();
    await world.expectNextUntouched();
    expect(engine.chatReads, before);
  });

  // The list below reads the unsent text of the first session again at the
  // moment of the sign-out, and gets it when the next one is already there.
  testWidgets('account deletion clears the session and unsent text', (
    tester,
  ) async {
    final world = _World(tester);
    await world.start();
    await _tap(tester, find.text('@alice'));
    await tester.enterText(find.byType(TextField), 'Unsent words');
    await tester.pump();
    await _tap(tester, find.byTooltip('Back'));
    expect(find.text('Unsent words'), findsOneWidget);
    final deletion = world.container
        .read(sessionControllerProvider.notifier)
        .deleteAccount('password');
    await world.expectNothingLeft();
    expect(await deletion, isTrue);
    expect(world.store.session, isNull);
    expect(world.engine.drafts, isEmpty);
    expect(find.textContaining('Unsent words'), findsNothing);
    expect(find.text('Your account was deleted.'), findsOneWidget);
  });

  for (final (name, handle, peer) in [
    ('the same account', 'anna', 'alice'),
    ('another account', 'bob', 'carol'),
  ]) {
    testWidgets('unsent text in the chat list ends with the session: $name '
        'signs in (ADR-061)', (tester) async {
      final world = _World(tester);
      final engine = world.engine;
      await world.start();
      await _tap(tester, find.text('@alice'));
      await tester.enterText(find.byType(TextField), 'Unsent words');
      await tester.pump();
      await _tap(tester, find.byTooltip('Back'));
      expect(find.text('Draft:'), findsOneWidget);
      expect(find.text('Unsent words'), findsOneWidget);

      final late = engine.listGate = _Gate();
      engine.changeConversations();
      await tester.pumpAndSettle();
      expect(late.entered, isTrue);
      engine.listGate = null;
      final signedOut = world.container
          .read(sessionControllerProvider.notifier)
          .logout();
      await world.expectNothingLeft();
      await signedOut;
      expect(engine.drafts, isEmpty);

      void expectNoDraft() {
        expect(find.text('Draft:'), findsNothing);
        expect(find.textContaining('Unsent words'), findsNothing);
      }

      expectNoDraft();
      final next = engine.listGate = _Gate();
      await world.submitNext(handle);
      for (var frame = 0; frame < 60; frame += 1) {
        await tester.pump(const Duration(milliseconds: 16));
        expectNoDraft();
      }
      // Nothing of the first session fills the wait for the new list.
      expect(find.byType(ChatsScreen), findsOneWidget);
      expect(next.entered, isTrue);
      expect(find.byType(RelayChatRow), findsNothing);
      engine.listGate = null;
      next.open();
      await tester.pumpAndSettle();
      expect(find.text('@$peer'), findsOneWidget);
      late.open();
      for (var turn = 0; turn < 3; turn += 1) {
        await world.letRealWorkRun();
        await tester.pump(const Duration(milliseconds: 16));
        expectNoDraft();
      }
      engine.changeConversations();
      await tester.pumpAndSettle();
      expectNoDraft();
      await _tap(tester, find.text('@$peer'));
      expect(
        tester.widget<TextField>(find.byType(TextField)).controller!.text,
        isEmpty,
      );
      expect(tester.takeException(), isNull);
    });
  }
}
