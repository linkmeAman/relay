import 'dart:async';
import 'dart:io';
import 'dart:typed_data';

import 'package:flutter_test/flutter_test.dart';
import 'package:relay/bridge/generated/api.dart' as bridge_api;
import 'package:relay/bridge/generated/api/guest.dart' as guest;
import 'package:relay/bridge/generated/api/together.dart' as bridge;
import 'package:relay/bridge/generated/frb_generated.dart';
import 'package:relay/core/errors/relay_failure.dart';
import 'package:relay/features/campfire/data/bridge_guest_campfire_repository.dart';
import 'package:relay/features/campfire/domain/campfire_game.dart';
import 'package:relay/features/chat/data/bridge_chat_repository.dart';
import 'package:relay/services/engine/account_engine.dart';
import 'package:relay/services/secure_storage/database_key_store.dart';
import 'package:relay/services/secure_storage/secure_key_value_store.dart';

import '../../../support/fake_account_engine.dart';
import '../../../support/fake_rust_lib_api.dart';

class Storage implements SecureKeyValueStore {
  final values = <String, String>{};
  final events = <String>[];
  bool failDelete = false;
  @override
  Future<String?> read(String key) async => values[key];
  @override
  Future<void> write(String key, String value) async {
    values[key] = value;
  }

  @override
  Future<void> delete(String key) async {
    events.add('key');
    if (failDelete) throw StateError('delete');
    values.remove(key);
  }
}

class Api implements GuestCampfireBridgeApi {
  Api(this.storage);
  final Storage storage;
  int opens = 0;
  bool failOpen = false;
  bool failClear = false;
  Completer<void>? gate;
  Completer<void>? clearGate;
  String? savedCells;

  /// Whether the engine knows the account's database.
  bool configured = true;
  final copies = <String>[];

  void _needsAccount() {
    if (!configured) {
      throw const bridge_api.BridgeError(
        code: 'chat_not_configured',
        message: '',
      );
    }
  }

  @override
  Future<void> open(String directory, List<int> key) async {
    opens++;
    if (gate != null) await gate!.future;
    if (failOpen) throw StateError('open');
  }

  bridge.CampfireBoard board(String cells) => bridge.CampfireBoard(
    puzzleId: 'p-1-6',
    size: 6,
    areas: Uint8List(36),
    cells: cells,
    activeMs: 2000,
    hints: 1,
    conflicts: Uint8List.fromList([1]),
    night: bridge.CampfireNight.rain,
    nightCells: Uint8List.fromList([2]),
    nightBroken: false,
  );
  @override
  Future<bridge.CampfireBoard> game(String id) async => board('xf${'.' * 34}');
  @override
  Future<bridge.CampfireBoard> save(
    String id,
    String cells,
    int activeMs,
  ) async {
    savedCells = cells;
    return board(cells);
  }

  @override
  Future<bridge.CampfireBoard> hint(String id, int activeMs) async =>
      board('.' * 36);
  @override
  Future<List<String>> solvedDays(String from, String to) async => [
    'd-2026-12-31',
  ];
  @override
  Future<guest.GuestProgress> progress() async {
    _needsAccount();
    return const guest.GuestProgress(
      solved: 1,
      started: 2,
      newForAccount: true,
    );
  }

  @override
  Future<bool> takeRecoveryNotice() async => false;
  @override
  Future<void> copy(String serverUrl, String userId, String sessionId) async {
    _needsAccount();
    copies.add('$serverUrl $userId $sessionId');
  }

  @override
  Future<void> clear(String directory) async {
    storage.events.add('database');
    if (clearGate != null) await clearGate!.future;
    if (failClear) throw StateError('clear');
  }
}

void main() {
  late Directory dir;
  late Storage storage;
  late Api api;
  late BridgeGuestCampfireRepository repository;
  late AccountEngine account;
  setUp(() async {
    dir = await Directory.systemTemp.createTemp();
    storage = Storage();
    api = Api(storage);
    account = FakeAccountEngine();
    repository = BridgeGuestCampfireRepository(
      storage,
      account: () => account,
      dataDirectory: () async => dir.path,
      api: api,
    );
  });
  tearDown(() => dir.delete(recursive: true));

  test(
    'parallel calls share one opening and use the account board mapper',
    () async {
      api.gate = Completer<void>();
      final first = repository.games.open('p-1-6');
      final second = repository.progress();
      await Future<void>.delayed(Duration.zero);
      api.gate!.complete();
      final game = await first;
      expect((await second).newForAccount, true);
      expect(api.opens, 1);
      expect(game.cells.take(2), [FireCell.mark, FireCell.fire]);
      expect(game.conflicts, {1});
      await repository.games.save(
        'p-1-6',
        game.cells,
        const Duration(seconds: 2),
      );
      expect(api.savedCells, 'xf${'.' * 34}');
    },
  );

  test('failed opening can be retried', () async {
    api.failOpen = true;
    final opened = repository.games.open('p-1-6');
    await expectLater(opened, throwsA(isA<RelayFailure>()));
    api.failOpen = false;
    expect((await repository.progress()).solved, 1);
    expect(api.opens, 2);
  });

  test('clear retries each failure in database then key order', () async {
    await repository.games.open('p-1-6');
    api.failClear = true;
    await expectLater(repository.clear(), throwsA(isA<RelayFailure>()));
    expect(storage.events, ['database']);
    api.failClear = false;
    storage.failDelete = true;
    await expectLater(repository.clear(), throwsA(isA<RelayFailure>()));
    expect(storage.events, ['database', 'database', 'key']);
    storage.failDelete = false;
    await repository.clear();
    expect(storage.events, ['database', 'database', 'key', 'database', 'key']);
    await repository.games.open('p-1-6');
    expect(api.opens, 2);
  });

  test('a board sent during a clear does not reach the new store', () async {
    final game = await repository.games.open('p-1-6');
    api.clearGate = Completer<void>();
    final clearing = repository.clear();
    final late = expectLater(
      repository.games.save('p-1-6', game.cells, Duration.zero),
      throwsA(
        isA<RelayFailure>().having((f) => f.code, 'code', RelayErrorCode.stale),
      ),
    );
    final again = repository.games.open('p-1-6');
    await pumpEventQueue();
    expect(api.opens, 1);
    api.clearGate!.complete();
    await clearing;
    await late;
    await again;
    expect(api.opens, 2);
    expect(api.savedCells, isNull);
  });

  test('opening goes on after a clear that failed', () async {
    await repository.games.open('p-1-6');
    api
      ..failClear = true
      ..clearGate = Completer<void>();
    final clearing = expectLater(
      repository.clear(),
      throwsA(isA<RelayFailure>()),
    );
    final waiting = repository.progress();
    await pumpEventQueue();
    api.clearGate!.complete();
    await clearing;
    expect((await waiting).solved, 1);
  });

  test('a broken key is a storage failure that clear repairs', () async {
    storage.values['relay.guest_db_key.v1'] = 'broken';
    await expectLater(
      repository.games.open('p-1-6'),
      throwsA(
        isA<RelayFailure>().having(
          (f) => f.code,
          'code',
          RelayErrorCode.storage,
        ),
      ),
    );
    expect(api.opens, 0);
    await repository.clear();
    await repository.games.open('p-1-6');
    expect(storage.values['relay.guest_db_key.v1'], isNot('broken'));
  });

  test('solved days are mapped and sharing needs an account', () async {
    final day = DateTime(2026, 12, 31);
    expect(await repository.games.solvedDays(day, day), [day]);
    await expectLater(
      repository.games.shareText('p-1-6'),
      throwsA(
        isA<RelayFailure>().having(
          (f) => f.code,
          'code',
          RelayErrorCode.notSignedIn,
        ),
      ),
    );
  });

  test('progress makes no key and no store for one who never played', () async {
    final progress = await repository.progress();
    expect((progress.solved, progress.started), (0, 0));
    expect(progress.newForAccount, isFalse);
    expect(storage.values, isEmpty);
    expect(api.opens, 0);

    // A database without its key is still an error, not "nothing played".
    await File('${dir.path}/campfire-guest.db').writeAsString('existing');
    await expectLater(
      repository.progress(),
      throwsA(
        isA<RelayFailure>().having(
          (f) => f.code,
          'code',
          RelayErrorCode.storage,
        ),
      ),
    );
    expect(storage.values, isEmpty);
  });

  group('right after a sign-in by hand, before any chat was read', () {
    late FakeRustLibApi engine;
    var signedIn = true;

    setUp(() async {
      signedIn = true;
      engine = FakeRustLibApi()
        ..onChatConfigure = ({required dataDir, required dbKey}) async {
          api.configured = true;
        };
      RustLib.initMock(api: engine);
      account = BridgeChatRepository(
        keyStore: SecureDatabaseKeyStore(storage),
        dataDirectory: () async => dir.path,
        isCurrentAccount: () => signedIn,
      );
      await repository.games.open('p-1-6');
      api.configured = false;
    });
    tearDown(RustLib.dispose);

    Matcher fails(RelayErrorCode code) =>
        throwsA(isA<RelayFailure>().having((f) => f.code, 'code', code));

    test('the account storage is configured, then compared', () async {
      expect((await repository.progress()).newForAccount, isTrue);
    });

    test('and saving configures it as well', () async {
      await repository.saveToAccount(
        serverUrl: 'https://a',
        userId: 'u-1',
        sessionId: 's-1',
      );
      expect(api.copies, ['https://a u-1 s-1']);
    });

    test(
      'a failed configuration is an error that can be tried again',
      () async {
        final configure = engine.onChatConfigure;
        engine.onChatConfigure = ({required dataDir, required dbKey}) async =>
            throw const bridge_api.BridgeError(code: 'internal', message: '');
        await expectLater(
          repository.progress(),
          fails(RelayErrorCode.internal),
        );
        engine.onChatConfigure = configure;
        expect((await repository.progress()).newForAccount, isTrue);
      },
    );

    test('an account that has ended is not configured', () async {
      signedIn = false;
      await expectLater(
        repository.progress(),
        fails(RelayErrorCode.notSignedIn),
      );
      expect(api.configured, isFalse);
      // Play goes on.
      await repository.games.open('p-1-6');
    });
  });
}
