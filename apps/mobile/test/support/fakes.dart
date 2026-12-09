import 'dart:async';

import 'package:relay/core/errors/relay_failure.dart';
import 'package:relay/features/settings/data/account_models.dart';
import 'package:relay/features/settings/data/account_repository.dart';
import 'package:relay/features/auth/data/auth_repository.dart';
import 'package:relay/features/devices/data/device_models.dart'
    as devices_models;
import 'package:relay/features/devices/data/devices_repository.dart';
import 'package:relay/features/profile/data/profile_models.dart';
import 'package:relay/features/profile/data/profile_repository.dart';
import 'package:relay/features/settings/data/settings_models.dart';
import 'package:relay/features/settings/data/settings_repository.dart';
import 'package:relay/services/secure_storage/session_store.dart';

StoredSession sampleSession({
  String refreshToken = 'refresh-token-123',
  String serverUrl = 'http://127.0.0.1:8080',
}) {
  return StoredSession(
    userId: 'user-1',
    deviceId: 'device-1',
    sessionId: 'session-1',
    refreshToken: refreshToken,
    serverUrl: serverUrl,
  );
}

class FakeSessionStore implements SessionStore {
  String? serverUrl;
  StoredSession? session;
  int clearCalls = 0;
  int writeCalls = 0;

  @override
  Future<String?> readServerUrl() async => serverUrl;

  @override
  Future<void> writeServerUrl(String value) async => serverUrl = value;

  @override
  Future<StoredSession?> readSession() async => session;

  @override
  Future<void> writeSession(StoredSession value) async {
    session = value;
    writeCalls += 1;
  }

  @override
  Future<void> clearSession() async {
    session = null;
    clearCalls += 1;
  }
}

class FakeAuthRepository implements AuthRepository {
  final Map<String, RelayFailure> failures = {};
  StoredSession loginResult = sampleSession();
  StoredSession? restoreResult;
  Completer<void>? loginGate;
  Completer<void>? restoreGate;
  int loginCalls = 0;
  int restoreCalls = 0;
  int registerCalls = 0;
  int verifyCalls = 0;
  int resendCalls = 0;
  int logoutCalls = 0;
  String? lastServerUrl;
  String? lastPlatform;
  String? lastDeviceName;
  String? lastVerifyCode;
  String? lastVerifyEmail;
  String? lastResetCode;
  String? lastResetEmail;
  String? lastResendEmail;

  RelayFailure? _failure(String method) => failures[method];

  @override
  Future<void> register({
    required String serverUrl,
    required String handle,
    required String email,
    required String password,
  }) async {
    registerCalls += 1;
    lastServerUrl = serverUrl;
    final failure = _failure('register');
    if (failure != null) throw failure;
  }

  @override
  Future<void> verifyEmail({
    required String serverUrl,
    required String email,
    required String code,
  }) async {
    verifyCalls += 1;
    lastVerifyCode = code;
    lastVerifyEmail = email;
    final failure = _failure('verify');
    if (failure != null) throw failure;
  }

  @override
  Future<StoredSession> login({
    required String serverUrl,
    required String handle,
    required String password,
    required String platform,
    String? deviceName,
  }) async {
    loginCalls += 1;
    lastServerUrl = serverUrl;
    lastPlatform = platform;
    lastDeviceName = deviceName;
    if (loginGate != null) await loginGate!.future;
    final failure = _failure('login');
    if (failure != null) throw failure;
    return loginResult;
  }

  @override
  Future<StoredSession> restore({
    required String serverUrl,
    required StoredSession session,
  }) async {
    restoreCalls += 1;
    if (restoreGate != null) await restoreGate!.future;
    final failure = _failure('restore');
    if (failure != null) throw failure;
    return restoreResult ?? session;
  }

  @override
  Future<void> forgotPassword({
    required String serverUrl,
    required String email,
  }) async {
    final failure = _failure('forgot');
    if (failure != null) throw failure;
  }

  @override
  Future<void> resendVerification({
    required String serverUrl,
    required String email,
  }) async {
    resendCalls += 1;
    lastResendEmail = email;
    final failure = _failure('resend');
    if (failure != null) throw failure;
  }

  @override
  Future<void> resetPassword({
    required String serverUrl,
    required String email,
    required String code,
    required String newPassword,
  }) async {
    lastResetCode = code;
    lastResetEmail = email;
    final failure = _failure('reset');
    if (failure != null) throw failure;
  }

  @override
  Future<void> logout({
    required String serverUrl,
    required StoredSession session,
  }) async {
    logoutCalls += 1;
    final failure = _failure('logout');
    if (failure != null) throw failure;
  }
}

class FakeAccountRepository implements AccountRepository {
  AccountIdentity identity = const AccountIdentity(
    userId: 'user-1',
    deviceId: 'device-1',
    sessionId: 'session-1',
  );
  List<RelayDevice> deviceList = const [
    RelayDevice(
      id: 'device-1',
      platform: 'android',
      name: 'This phone',
      current: true,
    ),
    RelayDevice(id: 'device-2', platform: 'ios', name: 'Old iPhone'),
  ];
  UserLookup lookupResult = const UserLookup(userId: 'user-2', handle: 'alice');
  final Map<String, RelayFailure> failures = {};
  Completer<void>? gate;
  int revokeCalls = 0;
  String? revokedDeviceId;

  RelayFailure? _failure(String method) => failures[method];

  Future<void> _wait() async {
    if (gate != null) await gate!.future;
  }

  @override
  Future<AccountIdentity> whoami() async {
    await _wait();
    final failure = _failure('whoami');
    if (failure != null) throw failure;
    return identity;
  }

  @override
  Future<List<RelayDevice>> devices() async {
    await _wait();
    final failure = _failure('devices');
    if (failure != null) throw failure;
    return deviceList;
  }

  @override
  Future<void> revokeDevice(String deviceId) async {
    revokeCalls += 1;
    revokedDeviceId = deviceId;
    final failure = _failure('revoke');
    if (failure != null) throw failure;
    deviceList = deviceList.where((device) => device.id != deviceId).toList();
  }

  @override
  Future<UserLookup> lookup(String handle) async {
    final failure = _failure('lookup');
    if (failure != null) throw failure;
    return lookupResult;
  }
}

class FakeDevicesRepository implements DevicesRepository {
  List<devices_models.RelayDevice> deviceList = const [
    devices_models.RelayDevice(
      id: 'device-1',
      platform: 'android',
      name: 'This phone',
      current: true,
    ),
    devices_models.RelayDevice(
      id: 'device-2',
      platform: 'ios',
      name: 'Old iPhone',
    ),
  ];
  final Map<String, RelayFailure> failures = {};
  Completer<void>? gate;
  int revokeCalls = 0;
  String? revokedDeviceId;

  @override
  Future<List<devices_models.RelayDevice>> list() async {
    if (gate != null) await gate!.future;
    final failure = failures['list'];
    if (failure != null) throw failure;
    return deviceList;
  }

  @override
  Future<void> revoke(String deviceId) async {
    revokeCalls += 1;
    revokedDeviceId = deviceId;
    final failure = failures['revoke'];
    if (failure != null) throw failure;
    deviceList = deviceList.where((device) => device.id != deviceId).toList();
  }
}

class FakeProfileRepository implements ProfileRepository {
  Me profile = const Me(
    userId: 'user-1',
    handle: 'alice',
    email: 'alice@example.com',
  );
  RelayFailure? failure;
  Completer<void>? gate;
  int meCalls = 0;

  @override
  Future<Me> me() async {
    meCalls += 1;
    if (gate != null) await gate!.future;
    final failure = this.failure;
    if (failure != null) throw failure;
    return profile;
  }
}

class FakeSettingsRepository implements SettingsRepository {
  TechnicalDetails details = const TechnicalDetails(
    userId: 'user-1',
    deviceId: 'device-1',
    sessionId: 'session-1',
  );
  RelayFailure? failure;
  Completer<void>? gate;
  int calls = 0;

  @override
  Future<TechnicalDetails> technicalDetails() async {
    calls += 1;
    if (gate != null) await gate!.future;
    final failure = this.failure;
    if (failure != null) throw failure;
    return details;
  }
}

RelayFailure failure(RelayErrorCode code) => RelayFailure(code);
