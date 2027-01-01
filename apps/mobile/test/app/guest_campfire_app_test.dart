import 'dart:async';
import 'dart:io';

import 'package:flutter/services.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:relay/app/app.dart';
import 'package:relay/app/bootstrap.dart';
import 'package:relay/app/taste_switch.dart';
import 'package:relay/bridge/generated/api.dart' as bridge;
import 'package:relay/bridge/generated/api/account.dart' as bridge_account;
import 'package:relay/bridge/generated/api/chat.dart' as bridge_chat;
import 'package:relay/bridge/generated/api/guest.dart' as bridge_guest;
import 'package:relay/bridge/generated/api/together.dart' as bridge_together;
import 'package:relay/bridge/generated/frb_generated.dart';
import 'package:relay/core/ui/components/relay_nav_bar.dart';
import 'package:relay/core/ui/components/relay_sheet.dart';
import 'package:relay/features/auth/application/session_controller.dart';
import 'package:relay/features/campfire/domain/campfire_game.dart';
import 'package:relay/features/campfire/presentation/widgets/camp_square.dart';
import 'package:relay/features/campfire/presentation/widgets/campfire_tile.dart';
import 'package:relay/features/chat/presentation/screens/chats_screen.dart';
import 'package:relay/services/secure_storage/secure_key_value_store.dart';
import 'package:relay/services/secure_storage/session_store.dart';

import '../core/ui/goldens/golden_harness.dart';
import '../services/engine/engine_service_test.dart';
import '../support/campfire_app.dart';
import '../support/fake_rust_lib_api.dart';
import '../support/fakes.dart';

const _server = 'http://127.0.0.1:8080';

class _KeyValues implements SecureKeyValueStore {
  final values = <String, String>{};

  @override
  Future<String?> read(String key) async => values[key];

  @override
  Future<void> write(String key, String value) async => values[key] = value;

  @override
  Future<void> delete(String key) async => values.remove(key);
}

typedef _Boards = Map<String, String>;

/// The engine with guest play and the accounts. As the real one, it can't say
/// anything about an account before it knows where the databases are.
class _Engine extends FakeRustLibApi {
  _Engine() {
    onLogin = ({required handle, required password}) async {
      user = 'user-1';
      session = 'session-${++_logins}';
      // The worst case: nobody told a fresh engine before the sign-in.
      configured = false;
      return bridge_account.StoredSession(
        userId: 'user-1',
        deviceId: 'device-1',
        sessionId: session!,
        refreshToken: 'refresh-$_logins',
      );
    };
    onLogout = ({required sessionId}) async {
      if (sessionId == session) user = session = null;
    };
    onRestore = ({required stored}) async {
      user = stored.userId;
      session = stored.sessionId;
      return stored;
    };
    onChatConfigure = ({required dataDir, required dbKey}) async {
      if (!started) throw _error('invalid_state');
      await turnedAway?.future;
      configured = true;
    };
    onMe = onMeCached = () async {
      _account();
      return const bridge_account.Me(
        userId: 'user-1',
        handle: 'anna',
        email: 'me@example.com',
      );
    };
    onChatOpenOutcome = () async {
      _account();
      return bridge_chat.ChatOpenOutcome(
        recovered: false,
        pendingRestored: BigInt.zero,
        pendingLost: BigInt.zero,
      );
    };
  }

  String? user;
  String? session;
  int _logins = 0;
  bool started = false;
  bool configured = false;

  /// When set, the chats are still being prepared while guest progress is
  /// compared for the first time: that comparison is turned away.
  Completer<void>? turnedAway;
  bool guestOpen = false;
  final _Boards guest = {};
  final Map<String, _Boards> accounts = {};
  final copies = <(String, String, String)>[];

  /// Holds back a copy before it compares the session, as the lock does that
  /// an account change holds.
  Completer<void>? copyGate;

  _Boards _account() {
    if (!configured) throw _error('chat_not_configured');
    final user = this.user;
    if (user == null) throw _error('not_signed_in');
    return accounts.putIfAbsent(user, () => {});
  }

  _Boards get _guest => guestOpen ? guest : throw _error('invalid_state');

  static bridge.BridgeError _error(String code) =>
      bridge.BridgeError(code: code, message: '');

  static bridge_together.CampfireBoard _board(_Boards boards, String id) =>
      bridge_together.CampfireBoard(
        puzzleId: id,
        size: 7,
        areas: Uint8List.fromList(areasOf(7)),
        cells: boards[id] ?? '.' * 49,
        activeMs: 0,
        hints: 0,
        conflicts: Uint8List(0),
        night: bridge_together.CampfireNight.clear,
        nightCells: Uint8List(0),
        nightBroken: false,
      );

  @override
  Future<void> crateApiGuestGuestOpen({
    required String directory,
    required List<int> key,
  }) async => guestOpen = true;

  @override
  Future<bool> crateApiGuestGuestTakeRecoveryNotice() async => false;

  @override
  Future<bridge_together.CampfireBoard> crateApiGuestGuestGame({
    required String puzzleId,
  }) async => _board(_guest, puzzleId);

  @override
  Future<bridge_together.CampfireBoard> crateApiGuestGuestSave({
    required String puzzleId,
    required String cells,
    required int activeMs,
  }) async {
    _guest[puzzleId] = cells;
    return _board(_guest, puzzleId);
  }

  // One solved day, so "How to play" does not open by itself.
  @override
  Future<List<String>> crateApiGuestGuestSolvedDays({
    required String fromId,
    required String toId,
  }) async => ['d-2026-12-30'];

  @override
  Future<bridge_guest.GuestProgress> crateApiGuestGuestProgress() async {
    final guest = _guest;
    final turnedAway = this.turnedAway;
    if (user != null && !configured && turnedAway?.isCompleted == false) {
      turnedAway!.complete();
    }
    final account = user == null ? null : _account();
    return bridge_guest.GuestProgress(
      solved: 0,
      started: guest.length,
      newForAccount:
          account != null &&
          guest.entries.any((e) => account[e.key] != e.value),
    );
  }

  @override
  Future<void> crateApiGuestGuestCopyToAccount({
    required String serverUrl,
    required String userId,
    required String sessionId,
  }) async {
    await copyGate?.future;
    final account = _account();
    if (userId != user || sessionId != session) throw _error('not_signed_in');
    copies.add((serverUrl, userId, sessionId));
    account.addAll(_guest);
  }

  @override
  Future<bridge_together.CampfireBoard> crateApiTogetherCampfireOpen({
    required String puzzleId,
  }) async => _board(_account(), puzzleId);

  @override
  Future<bridge_together.CampfireBoard> crateApiTogetherCampfireSave({
    required String puzzleId,
    required String cells,
    required int activeMs,
  }) async {
    _account()[puzzleId] = cells;
    return _board(_account(), puzzleId);
  }

  @override
  Future<List<String>> crateApiTogetherCampfireSolvedDays({
    required String fromId,
    required String toId,
  }) async => ['d-2026-12-30'];

  @override
  Future<List<bridge_chat.ChatSummary>> crateApiChatChatConversations() async {
    _account();
    return const [];
  }

  @override
  Future<void> crateApiChatChatRefreshConversations() async {}

  @override
  Stream<bool> crateApiTasteTasteUnsentStream() =>
      Stream.fromFuture(Completer<bool>().future);

  @override
  Stream<bridge_chat.ChatChangeEvent> crateApiChatChatChangesStream() =>
      Stream.fromFuture(Completer<bridge_chat.ChatChangeEvent>().future);

  @override
  Stream<bridge_chat.ChatSyncState> crateApiChatChatStateStream() =>
      Stream.fromFuture(Completer<bridge_chat.ChatSyncState>().future);
}

class _EngineBridge extends FakeEngineBridge {
  _EngineBridge(this.engine);

  final _Engine engine;

  @override
  void start({
    required String serverUrl,
    required String platform,
    String? deviceName,
  }) {
    super.start(
      serverUrl: serverUrl,
      platform: platform,
      deviceName: deviceName,
    );
    engine.started = true;
  }
}

/// The whole app, wired as in `main`: only the engine, the storage and the
/// platform behind it are replaced.
class _World {
  _World(this.tester, {this.bar = false});

  final WidgetTester tester;

  /// Whether the app has the bottom bar of the Memes build.
  final bool bar;
  final engine = _Engine();
  final store = FakeSessionStore()..serverUrl = _server;
  final keys = _KeyValues();
  final files = Directory.systemTemp.createTempSync('relay-guest-app');

  late final ProviderContainer container;

  Future<void> start() async {
    addTearDown(() => files.deleteSync(recursive: true));
    const paths = MethodChannel('plugins.flutter.io/path_provider');
    final messenger = tester.binding.defaultBinaryMessenger
      ..setMockMethodCallHandler(paths, (_) async => files.path);
    addTearDown(() => messenger.setMockMethodCallHandler(paths, null));
    RustLib.initMock(api: engine);
    addTearDown(RustLib.dispose);
    final services = await bootstrap(
      sessionStore: store,
      bridge: _EngineBridge(engine),
      platform: 'android',
      deviceName: 'Relay Android',
    );
    addTearDown(services.engineService.dispose);
    container = ProviderContainer.test(
      overrides: [
        ...services.app(const SizedBox.shrink()).overrides,
        secureKeyValueStoreProvider.overrideWithValue(keys),
        tasteSwitchProvider.overrideWithValue(bar),
      ],
    );
    await tester.pumpWidget(
      UncontrolledProviderScope(container: container, child: const RelayApp()),
    );
    await settle();
  }

  /// Looking for the guest's database needs more than the test clock.
  Future<void> settle() async {
    for (var turn = 0; turn < 3; turn += 1) {
      await tester.pump();
      await tester.runAsync(
        () => Future<void>.delayed(const Duration(milliseconds: 20)),
      );
      await tester.pumpAndSettle();
    }
  }

  /// Fills in the page that is open and sends it.
  Future<void> signIn() async {
    await tester.enterText(find.byType(TextField).first, 'anna');
    await tester.enterText(find.byType(TextField).last, 'password123');
    await tap(find.text('Sign in').last);
  }

  Future<void> tap(Finder finder) async {
    await tester.tap(finder);
    await settle();
  }
}

void main() {
  final question = find.text('Save guest progress to @anna?');

  testWidgets('first install: guest play, a sign-in by hand, and the progress '
      'is saved', (tester) async {
    debugDefaultServerUrlOverride = '';
    addTearDown(() => debugDefaultServerUrlOverride = null);
    final world = _World(tester);
    world.store.serverUrl = null;
    final engine = world.engine..turnedAway = Completer<void>();
    await world.start();
    await world.tap(find.text('Play without an account'));
    await world.tap(campfireSquare(1));
    final MapEntry(key: puzzle, value: board) = engine.guest.entries.single;
    expect(board, '.x${'.' * 47}');
    expect(engine.started, isFalse);

    await world.tap(find.text('Sign in'));
    await tester.enterText(
      find.widgetWithText(TextField, 'Server address'),
      _server,
    );
    await world.tap(find.text('Save'));
    await world.signIn();

    // Chats stays in front the whole time. The first comparison came too early.
    expect(engine.turnedAway!.isCompleted, isTrue);
    expect(find.byType(ChatsScreen), findsOneWidget);
    expect(question, findsOneWidget);
    expect(find.text('1 puzzle started'), findsOneWidget);
    expect(engine.copies, isEmpty);
    await world.tap(find.text('Save progress'));
    expect(question, findsNothing);
    expect(find.text('Guest progress saved.'), findsOneWidget);
    expect(engine.copies, [(_server, 'user-1', 'session-1')]);
    expect(engine.accounts['user-1'], {puzzle: board});

    // The account's own puzzle has the mark, and nobody asks again.
    await world.tap(find.byType(CampfireTile));
    expect(
      tester
          .widget<CampSquare>(
            find.descendant(
              of: campfireSquare(1),
              matching: find.byType(CampSquare),
            ),
          )
          .cell,
      FireCell.mark,
    );
    expect(find.byTooltip('More options'), findsNothing);
    await world.tap(find.byTooltip('Back'));
    expect(find.byType(ChatsScreen), findsOneWidget);
    expect(question, findsNothing);
  });

  testWidgets('"Not now" is asked once; Campfire still offers it', (
    tester,
  ) async {
    final world = _World(tester);
    await world.start();
    await world.tap(find.text('Play without an account'));
    await world.tap(campfireSquare(1));
    await world.tap(find.text('Sign in'));
    await world.signIn();
    await world.tap(find.text('Not now'));
    await world.tap(find.byType(CampfireTile));
    await world.tap(find.byTooltip('More options'));
    expect(find.text('Save guest progress'), findsOneWidget);
    await tester.tapAt(const Offset(10, 300));
    await world.settle();
    await world.tap(find.byTooltip('Back'));
    expect(find.byType(ChatsScreen), findsOneWidget);
    expect(question, findsNothing);
    expect(world.engine.copies, isEmpty);
  });

  testWidgets('a save that waits while the session ends is not done in the '
      'next one, also for the same account', (tester) async {
    final world = _World(tester);
    final engine = world.engine;
    await world.start();
    await world.tap(find.text('Play without an account'));
    await world.tap(campfireSquare(1));
    await world.tap(find.text('Sign in'));
    await world.signIn();
    final gate = engine.copyGate = Completer<void>();
    await tester.tap(find.text('Save progress'));
    await tester.pump();

    final session = world.container.read(sessionControllerProvider.notifier);
    unawaited(session.logout());
    for (var turn = 0; engine.user != null || turn < 5; turn += 1) {
      await tester.pump(const Duration(milliseconds: 10));
    }
    await world.settle();
    expect(question, findsNothing);
    await world.tap(find.text('I already have an account'));
    await world.signIn();
    expect(engine.session, 'session-2');
    gate.complete();
    await world.settle();

    // Nothing was saved; the new session gets its own question.
    expect(engine.copies, isEmpty);
    expect(engine.accounts['user-1'], isEmpty);
    expect(find.text('Guest progress saved.'), findsNothing);
    expect(question, findsOneWidget);
    await world.tap(find.text('Save progress'));
    expect(engine.copies, [(_server, 'user-1', 'session-2')]);
    expect(engine.accounts['user-1'], engine.guest);
  });

  group('over the bottom bar', () {
    setUpAll(loadGoldenFonts);
    setUp(() => WidgetController.hitTestWarningShouldBeFatal = true);
    tearDown(() => WidgetController.hitTestWarningShouldBeFatal = false);

    final bar = find.byType(RelayNavBar);
    final save = find.text('Save progress');
    final notNow = find.text('Not now');

    Future<_World> ask(WidgetTester tester, Size size, double text) async {
      final world = _World(tester, bar: true);
      await world.start();
      await world.tap(find.text('Play without an account'));
      await world.tap(campfireSquare(1));
      await world.tap(find.text('Sign in'));
      await world.signIn();
      tester.view
        ..physicalSize = size
        ..devicePixelRatio = 1;
      addTearDown(tester.view.reset);
      tester.platformDispatcher.textScaleFactorTestValue = text;
      addTearDown(tester.platformDispatcher.clearTextScaleFactorTestValue);
      await world.settle();
      expect(question, findsOneWidget);
      // The bar is there, but under the question.
      expect(bar, findsOneWidget);
      expect(bar.hitTestable(), findsNothing);
      return world;
    }

    for (final (size, text) in [
      (const Size(360, 640), 1.0),
      (const Size(320, 568), 2.0),
    ]) {
      final name = '${size.width.toInt()}x${size.height.toInt()}, text $text';

      void toTheEnd(WidgetTester tester) {
        final position = tester
            .state<ScrollableState>(
              find.descendant(
                of: find.byType(RelaySheetBody),
                matching: find.byType(Scrollable),
              ),
            )
            .position;
        position.jumpTo(position.maxScrollExtent);
      }

      testWidgets('both buttons can be reached, $name', (tester) async {
        final world = await ask(tester, size, text);
        if (text > 1) toTheEnd(tester);
        await tester.pump();
        expect(save.hitTestable(), findsOneWidget);
        expect(notNow.hitTestable(), findsOneWidget);
        await world.tap(notNow);
        expect(question, findsNothing);
        expect(world.engine.copies, isEmpty);
        expect(bar.hitTestable(), findsOneWidget);
      });

      testWidgets('saving says so above the bar, $name', (tester) async {
        final world = await ask(tester, size, text);
        if (text > 1) toTheEnd(tester);
        await tester.pump();
        await world.tap(save);
        expect(question, findsNothing);
        expect(world.engine.copies, hasLength(1));
        final saved = find.text('Guest progress saved.');
        expect(saved.hitTestable(), findsOneWidget);
        expect(
          tester.getRect(find.byType(SnackBar)).bottom,
          lessThanOrEqualTo(tester.getRect(bar).top),
        );
      });
    }

    testWidgets('Back closes the question and stays on Chats', (tester) async {
      await ask(tester, const Size(360, 640), 1);
      await tester.binding.handlePopRoute();
      await tester.pumpAndSettle();
      expect(question, findsNothing);
      expect(find.byType(ChatsScreen).hitTestable(), findsOneWidget);
    });

    testWidgets('a sign-out takes the question away', (tester) async {
      final world = await ask(tester, const Size(360, 640), 1);
      unawaited(
        world.container.read(sessionControllerProvider.notifier).logout(),
      );
      await world.settle();
      expect(question, findsNothing);
      expect(find.text('Play without an account'), findsOneWidget);
      expect(tester.takeException(), isNull);
    });
  });

  testWidgets('a restored session gets no question', (tester) async {
    final world = _World(tester);
    world.store.session = sampleSession(serverUrl: _server);
    world.keys.values['relay.guest_db_key.v1'] = 'A' * 43;
    world.engine.guest['d-2026-12-30'] = 'x${'.' * 48}';
    await world.start();
    expect(find.byType(ChatsScreen), findsOneWidget);
    expect(question, findsNothing);
    // There is something to save: only the question is missing.
    await world.tap(find.byType(CampfireTile));
    await world.tap(find.byTooltip('More options'));
    expect(find.text('Save guest progress'), findsOneWidget);
  });

  testWidgets('an account that never played as a guest leaves no guest store', (
    tester,
  ) async {
    final world = _World(tester);
    world.store.session = sampleSession(serverUrl: _server);
    await world.start();
    await world.tap(find.byType(CampfireTile));
    expect(world.engine.guestOpen, isFalse);
    expect(world.keys.values.keys, isNot(contains('relay.guest_db_key.v1')));
  });
}
