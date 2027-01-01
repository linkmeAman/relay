import 'dart:async';
import 'dart:typed_data';

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:relay/bridge/generated/api.dart' as bridge;
import 'package:relay/bridge/generated/api/account.dart' as bridge_account;
import 'package:relay/bridge/generated/frb_generated.dart';
import 'package:relay/core/errors/relay_failure.dart';
import 'package:relay/features/auth/application/session_controller.dart';
import 'package:relay/features/auth/application/session_state.dart';
import 'package:relay/features/auth/data/auth_repository.dart';
import 'package:relay/features/auth/data/bridge_auth_repository.dart';
import 'package:relay/services/engine/engine_service.dart';
import 'package:relay/services/secure_storage/database_key_store.dart';
import 'package:relay/services/secure_storage/session_store.dart';
import 'package:relay/services/secure_storage/secure_key_value_store.dart';
import 'package:relay/services/secure_storage/guest_database_key_store.dart';

import '../../../services/engine/engine_service_test.dart';
import '../../../support/fake_rust_lib_api.dart';
import '../../../support/fakes.dart';

class _KeyValues implements SecureKeyValueStore {
  final values = <String, String>{};
  @override
  Future<String?> read(String key) async => values[key];
  @override
  Future<void> write(String key, String value) async {
    values[key] = value;
  }

  @override
  Future<void> delete(String key) async {
    values.remove(key);
  }
}

class _KeyStore implements DatabaseKeyStore {
  Object? readError;
  Completer<void>? gate;
  final Completer<void> asked = Completer<void>();

  @override
  Future<Uint8List> readOrCreate() async {
    if (!asked.isCompleted) asked.complete();
    await gate?.future;
    final error = readError;
    if (error != null) throw error;
    return Uint8List.fromList(List.filled(32, 7));
  }

  @override
  Future<void> delete() async {}
}

void main() {
  late FakeRustLibApi api;
  late _KeyStore keyStore;
  late FakeEngineBridge engineBridge;
  late EngineService engineService;
  late BridgeAuthRepository repository;

  setUp(() {
    api = FakeRustLibApi();
    RustLib.initMock(api: api);
    engineBridge = FakeEngineBridge();
    engineService = EngineService(
      bridge: engineBridge,
      sessionStore: FakeSessionStore(),
      platform: 'android',
      deviceName: 'Relay Android',
    );
    keyStore = _KeyStore();
    repository = BridgeAuthRepository(
      engineService: engineService,
      keyStore: keyStore,
      dataDirectory: () async => '/private/data',
    );
  });

  tearDown(() async {
    await engineService.dispose();
    RustLib.dispose();
  });

  test(
    'login switches server URL before calling accountLogin and maps session',
    () async {
      api.onLogin = ({required handle, required password}) async {
        expect(handle, 'alice');
        expect(password, 'secret');
        expect(engineService.currentServerUrl, 'http://192.168.1.9:8080');
        return const bridge_account.StoredSession(
          userId: 'u-1',
          deviceId: 'd-1',
          sessionId: 's-1',
          refreshToken: 'r-1',
        );
      };

      final session = await repository.login(
        serverUrl: 'http://192.168.1.9:8080',
        handle: 'alice',
        password: 'secret',
        platform: 'android',
        deviceName: 'Relay Android',
      );

      expect(
        session,
        const StoredSession(
          userId: 'u-1',
          deviceId: 'd-1',
          sessionId: 's-1',
          refreshToken: 'r-1',
        ),
      );
    },
  );

  test('bridge errors map to typed RelayFailure codes', () async {
    api.onLogin = ({required handle, required password}) async {
      throw const bridge.BridgeError(
        code: 'invalid_credentials',
        message: 'wrong password',
      );
    };

    await expectLater(
      repository.login(
        serverUrl: 'http://127.0.0.1:8080',
        handle: 'apptest',
        password: 'wrong-password-1',
        platform: 'android',
      ),
      throwsA(
        isA<RelayFailure>().having(
          (f) => f.code,
          'code',
          RelayErrorCode.invalidCredentials,
        ),
      ),
    );
  });

  test(
    'restore passes StoredSession through and returns rotated session',
    () async {
      api.onRestore = ({required stored}) async {
        expect(stored.refreshToken, 'old-refresh');
        return const bridge_account.StoredSession(
          userId: 'u-1',
          deviceId: 'd-1',
          sessionId: 's-1',
          refreshToken: 'new-refresh',
        );
      };

      final rotated = await repository.restore(
        serverUrl: 'http://127.0.0.1:8080',
        session: sampleSession(refreshToken: 'old-refresh'),
        isCurrent: () => true,
      );

      expect(rotated.refreshToken, 'new-refresh');
    },
  );

  group('a refused restore can remove the drafts (ADR-061)', () {
    late List<String> calls;

    setUp(() {
      calls = [];
      api
        ..onChatConfigure = ({required dataDir, required dbKey}) async {
          expect(engineService.currentServerUrl, 'http://127.0.0.1:8080');
          expect(dataDir, '/private/data');
          expect(dbKey, List.filled(32, 7));
          calls.add('configure');
        }
        ..onRestore = ({required stored}) async {
          calls.add('restore');
          return stored;
        };
    });

    Future<void> restore({bool Function()? isCurrent}) => repository.restore(
      serverUrl: 'http://127.0.0.1:8080',
      session: sampleSession(),
      isCurrent: isCurrent ?? () => true,
    );

    test('the engine knows the database before it restores', () async {
      await restore();
      expect(calls, ['configure', 'restore']);
    });

    test('an unreadable key or a refused configuration does not stop the '
        'restore', () async {
      keyStore.readError = const DatabaseKeyCorrupted();
      await restore();
      expect(calls, ['restore']);

      keyStore.readError = null;
      api.onChatConfigure = ({required dataDir, required dbKey}) async =>
          throw const bridge.BridgeError(code: 'internal', message: '');
      await restore();
      expect(calls, ['restore', 'restore']);
    });
  });

  group('a restore that is overtaken while it waits for the key', () {
    const server = 'http://127.0.0.1:8080';
    late List<String> calls;

    setUp(() {
      calls = [];
      keyStore.gate = Completer<void>();
      api
        ..onChatConfigure = ({required dataDir, required dbKey}) async {
          calls.add('configure');
        }
        ..onRestore = ({required stored}) async {
          calls.add('restore ${stored.userId}');
          return stored;
        }
        ..onLogin = ({required handle, required password}) async {
          calls.add('login');
          return const bridge_account.StoredSession(
            userId: 'user-2',
            deviceId: 'device-2',
            sessionId: 'session-2',
            refreshToken: 'second',
          );
        };
    });

    testWidgets('timed out, then another account signed in: the engine never '
        'gets the old session', (tester) async {
      final store = FakeSessionStore()
        ..serverUrl = server
        ..session = sampleSession(serverUrl: server);
      // Made here, so that all of it runs on the clock of this test.
      keyStore = _KeyStore()..gate = Completer<void>();
      final engineService = EngineService(
        bridge: FakeEngineBridge(),
        sessionStore: store,
        platform: 'android',
      );
      addTearDown(() => tester.runAsync(engineService.dispose));
      final repository = BridgeAuthRepository(
        engineService: engineService,
        keyStore: keyStore,
        dataDirectory: () async => '/private/data',
      );
      final container = ProviderContainer(
        overrides: [
          authRepositoryProvider.overrideWithValue(repository),
          sessionStoreProvider.overrideWithValue(store),
          engineServiceProvider.overrideWithValue(engineService),
        ],
      );
      addTearDown(container.dispose);
      final controller = container.read(sessionControllerProvider.notifier);
      unawaited(controller.restore());
      await tester.pump();
      await tester.pump(SessionController.restoreTimeout);
      expect(
        container.read(sessionControllerProvider).status,
        SessionStatus.restoreFailed,
      );
      final login = controller.login(
        serverUrl: server,
        handle: 'bob',
        password: 'password123',
      );
      await tester.pump();
      expect(await login, isTrue);

      keyStore.gate!.complete();
      await tester.pump();

      expect(calls, ['login']);
      expect(
        container.read(sessionControllerProvider).identity?.userId,
        'user-2',
      );
    });

    test('the engine moved to another server: it never gets the old '
        'session', () async {
      final restore = repository.restore(
        serverUrl: server,
        session: sampleSession(),
        isCurrent: () => true,
      );
      final refused = expectLater(restore, throwsA(isA<RelayFailure>()));
      await keyStore.asked.future;
      await engineService.ensureStarted('http://10.0.2.2:8080');
      keyStore.gate!.complete();
      await refused;
      expect(calls, isEmpty);
    });

    test('given up while the engine takes the key: the session stays '
        'here', () async {
      var current = true;
      keyStore.gate = null;
      api.onChatConfigure = ({required dataDir, required dbKey}) async {
        calls.add('configure');
        current = false;
      };
      await expectLater(
        repository.restore(
          serverUrl: server,
          session: sampleSession(),
          isCurrent: () => current,
        ),
        throwsA(isA<RelayFailure>()),
      );
      expect(calls, ['configure']);
    });
  });

  test(
    'account deletion and sign-out leave the guest key in secure storage',
    () async {
      final storage = _KeyValues();
      final guestKeys = GuestDatabaseKeyStore(storage, '/private/data');
      final key = await guestKeys.readOrCreate();
      final auth = BridgeAuthRepository(
        engineService: engineService,
        keyStore: SecureDatabaseKeyStore(storage),
        dataDirectory: () async => '/private/data',
      );
      api.onDeleteAccount = ({required password}) async =>
          bridge_account.AccountDeletionResult.deleted;
      api.onLogout = ({required sessionId}) async {};
      expect(await auth.deleteAccount('password'), isTrue);
      await auth.signOutRunningEngine(sessionId: 's-1');
      await SecureSessionStore(storage).clearSession();
      expect(await guestKeys.readOrCreate(), key);
      expect(storage.values.containsKey('relay.guest_db_key.v1'), isTrue);
    },
  );

  // The engine's task starts with this call, so a stop of the engine ends it. A
  // wait before the call could let it reach the next account instead.
  test('signOutRunningEngine is with the engine when it returns', () async {
    final logouts = <String>[];
    api.onLogout = ({required sessionId}) async => logouts.add(sessionId);

    final done = repository.signOutRunningEngine(sessionId: 's-1');

    expect(logouts, ['s-1']);
    await done;
  });

  test('signOutRunningEngine signs out without starting an engine', () async {
    final logouts = <String>[];
    api.onLogout = ({required sessionId}) async => logouts.add(sessionId);

    await repository.signOutRunningEngine(sessionId: 's-1');

    expect(logouts, ['s-1']);
    expect(engineBridge.startedUrls, isEmpty);
  });

  // The engine can have started for the next session while this call waited, so
  // it has to say which one it means.
  test('logout names its session to the engine', () async {
    final logouts = <String>[];
    api.onLogout = ({required sessionId}) async {
      logouts.add(sessionId);
      throw const bridge.BridgeError(code: 'not_signed_in', message: '');
    };

    await expectLater(
      repository.logout(serverUrl: 'http://127.0.0.1:8080', sessionId: 's-1'),
      throwsA(isA<RelayFailure>()),
    );

    expect(logouts, ['s-1']);
  });

  // ADR-051: the password and the handle travel in the same request as the
  // code; without a handle the server claims the one it stored.
  test('verifyEmail passes the code, password and handle through', () async {
    final sent = <(String, String, String, String?)>[];
    api.onVerifyEmail =
        ({required email, required code, required newPassword, handle}) async {
          sent.add((email, code, newPassword, handle));
        };

    await repository.verifyEmail(
      serverUrl: 'http://127.0.0.1:8080',
      email: 'a@example.test',
      code: '483920',
      newPassword: ' chosen password ',
      handle: 'alice',
    );
    await repository.verifyEmail(
      serverUrl: 'http://127.0.0.1:8080',
      email: 'a@example.test',
      code: '483920',
      newPassword: ' chosen password ',
    );

    expect(sent, [
      ('a@example.test', '483920', ' chosen password ', 'alice'),
      ('a@example.test', '483920', ' chosen password ', null),
    ]);
  });

  test('verifyEmail maps handle_taken', () async {
    api.onVerifyEmail =
        ({required email, required code, required newPassword, handle}) async =>
            throw const bridge.BridgeError(
              code: 'handle_taken',
              message: 'handle taken',
            );

    await expectLater(
      repository.verifyEmail(
        serverUrl: 'http://127.0.0.1:8080',
        email: 'a@example.test',
        code: '483920',
        newPassword: 'chosen password',
        handle: 'alice',
      ),
      throwsA(
        isA<RelayFailure>().having(
          (f) => f.code,
          'code',
          RelayErrorCode.handleTaken,
        ),
      ),
    );
  });
}
