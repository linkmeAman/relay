import 'dart:async';

import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:relay/app/bootstrap.dart';
import 'package:relay/bridge/generated/api/together.dart' as bridge;
import 'package:relay/bridge/generated/frb_generated.dart';
import 'package:relay/features/auth/application/session_controller.dart';
import 'package:relay/features/auth/application/session_state.dart';
import 'package:relay/features/campfire/application/campfire_play_controller.dart';
import 'package:relay/features/campfire/application/campfire_play_state.dart';
import 'package:relay/features/campfire/application/campfire_providers.dart';
import 'package:relay/features/campfire/domain/campfire_game.dart';
import 'package:relay/services/secure_storage/database_key_store.dart';
import 'package:relay/services/secure_storage/secure_key_value_store.dart';
import 'package:relay/services/secure_storage/session_store.dart';

import '../../../services/engine/engine_service_test.dart';
import '../../../support/campfire_fakes.dart';
import '../../../support/fake_rust_lib_api.dart';
import '../../../support/fakes.dart';

class _Session extends SessionController {
  @override
  SessionState build() => const SessionState(status: SessionStatus.signedOut);
  void signIn() => state = SessionState(
    status: SessionStatus.signedIn,
    identity: sampleSession().identity,
  );
  void signOut() => state = const SessionState(status: SessionStatus.signedOut);
}

class _KeyValues implements SecureKeyValueStore {
  final _values = <String, String>{};
  @override
  Future<String?> read(String key) async => _values[key];
  @override
  Future<void> write(String key, String value) async => _values[key] = value;
  @override
  Future<void> delete(String key) async => _values.remove(key);
}

class _KeyStore implements DatabaseKeyStore {
  @override
  Future<Uint8List> readOrCreate() async => Uint8List(32);
  @override
  Future<void> delete() async {}
}

/// The engine with an empty guest board, and the account's own board: a fire on
/// square 2.
class _Engine extends FakeRustLibApi {
  final List<String> saves = [];
  final List<String> guestSaves = [];
  final List<int> guestTimes = [];

  /// The guest's saves and clears that are done.
  final List<String> guestCalls = [];

  /// Holds back the answer to a guest save.
  Completer<void>? guestGate;

  /// Holds back the answer to a save of the account.
  Completer<void>? accountGate;

  bridge.CampfireBoard _board(String cells) => bridge.CampfireBoard(
    puzzleId: campfireDailyId,
    size: 7,
    areas: Uint8List.fromList(areasOf(7)),
    cells: cells,
    activeMs: 0,
    hints: 0,
    conflicts: Uint8List(0),
    night: bridge.CampfireNight.clear,
    nightCells: Uint8List(0),
    nightBroken: false,
  );

  @override
  Future<void> crateApiGuestGuestOpen({
    required String directory,
    required List<int> key,
  }) async {}

  @override
  Future<bridge.CampfireBoard> crateApiGuestGuestGame({
    required String puzzleId,
  }) async => _board('.' * 49);

  @override
  Future<bridge.CampfireBoard> crateApiGuestGuestSave({
    required String puzzleId,
    required String cells,
    required int activeMs,
  }) async {
    guestSaves.add(cells);
    guestTimes.add(activeMs);
    try {
      await guestGate?.future;
    } finally {
      guestCalls.add('save');
    }
    return _board(cells);
  }

  @override
  Future<void> crateApiGuestGuestClear({required String directory}) async =>
      guestCalls.add('clear');

  @override
  Future<bridge.CampfireBoard> crateApiTogetherCampfireOpen({
    required String puzzleId,
  }) async => _board('..f${'.' * 46}');

  @override
  Future<bridge.CampfireBoard> crateApiTogetherCampfireSave({
    required String puzzleId,
    required String cells,
    required int activeMs,
  }) async {
    saves.add(cells);
    await accountGate?.future;
    return _board(cells);
  }
}

void main() {
  TestWidgetsFlutterBinding.ensureInitialized();
  final provider = campfirePlayProvider(campfireDailyId);
  late _Engine engine;
  late ProviderContainer container;
  late Duration now;

  /// With the overrides the app itself is built with, so that bootstrap
  /// chooses whose puzzles are open.
  setUp(() async {
    TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger
        .setMockMethodCallHandler(
          const MethodChannel('plugins.flutter.io/path_provider'),
          (_) async => '/tmp/relay-campfire-test',
        );
    now = Duration.zero;
    engine = _Engine()
      ..onChatConfigure = ({required dataDir, required dbKey}) async {};
    RustLib.initMock(api: engine);
    addTearDown(RustLib.dispose);
    final services = await bootstrap(
      sessionStore: FakeSessionStore(),
      bridge: FakeEngineBridge(),
      platform: 'android',
      deviceName: 'Relay Android',
    );
    addTearDown(services.engineService.dispose);
    container = ProviderContainer.test(
      overrides: [
        ...services.app(const SizedBox.shrink()).overrides,
        sessionControllerProvider.overrideWith(_Session.new),
        databaseKeyStoreProvider.overrideWithValue(_KeyStore()),
        secureKeyValueStoreProvider.overrideWithValue(_KeyValues()),
        campfireElapsedProvider.overrideWithValue(() => now),
      ],
    );
    container.listen(provider, (_, _) {});
    // Opening the guest store looks for its file first.
    while (container.read(provider) is CampfireLoading) {
      await Future<void>.delayed(const Duration(milliseconds: 5));
    }
  });

  void signIn() =>
      (container.read(sessionControllerProvider.notifier) as _Session).signIn();
  CampfireGame game() => (container.read(provider) as CampfirePlay).game;

  test('a late guest save cannot change the account board', () async {
    final gate = engine.guestGate = Completer<void>();
    container.read(provider.notifier).tap(1);
    await pumpEventQueue();
    expect(engine.guestSaves, hasLength(1));
    signIn();
    await container.pump();
    await pumpEventQueue();
    expect(game().cells[2], FireCell.fire);
    gate.complete();
    await pumpEventQueue();
    expect(game().cells[1], FireCell.empty);
    expect(game().cells[2], FireCell.fire);
    expect(engine.saves, isEmpty);
  });

  for (final fails in [false, true]) {
    test('a move that waits for a save at the sign-in is kept for the guest, '
        'the save fails=$fails', () async {
      final gate = engine.guestGate = Completer<void>();
      final controller = container.read(provider.notifier)
        ..setInSight(true)
        ..tap(1);
      now = const Duration(seconds: 3);
      controller.tap(3);
      await pumpEventQueue();
      expect(engine.guestSaves, hasLength(1));
      // The save answers before anything has read the new account's puzzle.
      if (fails) {
        gate.completeError(StateError('save'));
        engine.guestGate = null;
      } else {
        gate.complete();
      }
      signIn();
      await pumpEventQueue();
      expect(engine.guestSaves, ['.x${'.' * 47}', '.x.x${'.' * 45}']);
      expect(engine.guestTimes, [0, 3000]);
      expect(game().cells[1], FireCell.empty);
      expect(game().cells[2], FireCell.fire);
      expect(game().cells[3], FireCell.empty);
      expect((container.read(provider) as CampfirePlay).trouble, isNull);
      expect(engine.saves, isEmpty);
    });
  }

  test('a move left behind that cannot be saved disturbs nobody', () async {
    final gate = engine.guestGate = Completer<void>();
    container.read(provider.notifier)
      ..tap(1)
      ..tap(3);
    await pumpEventQueue();
    gate.completeError(StateError('save'));
    signIn();
    await pumpEventQueue();
    expect(engine.guestSaves, hasLength(2));
    expect(game().cells[2], FireCell.fire);
    expect((container.read(provider) as CampfirePlay).trouble, isNull);
  });

  test('a clear waits for the moves that a sign-in left behind', () async {
    final gate = engine.guestGate = Completer<void>();
    final controller = container.read(provider.notifier)
      ..tap(1)
      ..tap(3);
    await pumpEventQueue();
    final actions = container.read(guestCampfireActionsProvider);
    final cleared = controller.prepareForClear().then((_) => actions.clear());
    signIn();
    await pumpEventQueue();
    expect(engine.guestCalls, isEmpty);
    gate.complete();
    await cleared;
    await pumpEventQueue();
    expect(engine.guestCalls, ['save', 'save', 'clear']);
    expect(engine.saves, isEmpty);
  });

  test('an account move that waits at the sign-out goes nowhere', () async {
    signIn();
    await pumpEventQueue();
    final gate = engine.accountGate = Completer<void>();
    container.read(provider.notifier)
      ..tap(1)
      ..tap(3);
    await pumpEventQueue();
    expect(engine.saves, hasLength(1));
    (container.read(sessionControllerProvider.notifier) as _Session).signOut();
    gate.complete();
    await pumpEventQueue();
    expect(engine.saves, hasLength(1));
    expect(engine.guestSaves, isEmpty);
  });
}
