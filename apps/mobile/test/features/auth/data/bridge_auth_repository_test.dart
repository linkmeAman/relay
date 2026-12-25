import 'dart:typed_data';

import 'package:flutter_test/flutter_test.dart';
import 'package:relay/bridge/generated/api.dart' as bridge;
import 'package:relay/bridge/generated/api/account.dart' as bridge_account;
import 'package:relay/bridge/generated/frb_generated.dart';
import 'package:relay/core/errors/relay_failure.dart';
import 'package:relay/features/auth/data/bridge_auth_repository.dart';
import 'package:relay/services/engine/engine_service.dart';
import 'package:relay/services/secure_storage/database_key_store.dart';
import 'package:relay/services/secure_storage/session_store.dart';

import '../../../services/engine/engine_service_test.dart';
import '../../../support/fake_rust_lib_api.dart';
import '../../../support/fakes.dart';

class _KeyStore implements DatabaseKeyStore {
  Object? readError;

  @override
  Future<Uint8List> readOrCreate() async {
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

    Future<void> restore() => repository.restore(
      serverUrl: 'http://127.0.0.1:8080',
      session: sampleSession(),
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

  test('signOutRunningEngine signs out without starting an engine', () async {
    var logouts = 0;
    api.onLogout = () async => logouts += 1;

    await repository.signOutRunningEngine();

    expect(logouts, 1);
    expect(engineBridge.startedUrls, isEmpty);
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
