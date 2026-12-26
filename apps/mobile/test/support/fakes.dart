import 'dart:async';

import 'package:relay/core/errors/relay_failure.dart';
import 'package:relay/features/auth/data/auth_repository.dart';
import 'package:relay/features/devices/data/device_models.dart';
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

  /// When set, the next [writeSession] waits on it before storing, so a test
  /// can hold one write in flight while another one starts. [writeAttempts]
  /// counts calls as they start, before any wait.
  Completer<void>? writeSessionGate;
  int writeAttempts = 0;

  @override
  Future<String?> readServerUrl() async => serverUrl;

  @override
  Future<void> writeServerUrl(String value) async => serverUrl = value;

  @override
  Future<StoredSession?> readSession() async => session;

  @override
  Future<void> writeSession(StoredSession value) async {
    writeAttempts += 1;
    final gate = writeSessionGate;
    writeSessionGate = null;
    if (gate != null) await gate.future;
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
  bool deletionResult = true;
  Completer<void>? deletionGate;
  int deletionCalls = 0;

  @override
  Future<bool> deleteAccount(String password) async {
    deletionCalls += 1;
    if (deletionGate != null) await deletionGate!.future;
    final failure = _failure('deleteAccount');
    if (failure != null) throw failure;
    return deletionResult;
  }

  final Map<String, RelayFailure> failures = {};
  StoredSession loginResult = sampleSession();
  StoredSession? restoreResult;
  Completer<void>? loginGate;
  Completer<void>? registerGate;
  Completer<void>? restoreGate;
  Completer<void>? verifyGate;
  Completer<void>? resendGate;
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
  String? lastVerifyPassword;
  String? lastVerifyHandle;
  String? lastRegisterPassword;
  String? lastLoginHandle;
  String? lastLoginPassword;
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
    lastRegisterPassword = password;
    if (registerGate != null) await registerGate!.future;
    final failure = _failure('register');
    if (failure != null) throw failure;
  }

  @override
  Future<void> verifyEmail({
    required String serverUrl,
    required String email,
    required String code,
    required String newPassword,
    String? handle,
  }) async {
    verifyCalls += 1;
    if (verifyGate != null) await verifyGate!.future;
    lastVerifyCode = code;
    lastVerifyEmail = email;
    lastVerifyPassword = newPassword;
    lastVerifyHandle = handle;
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
    lastLoginHandle = handle;
    lastLoginPassword = password;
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
    required bool Function() isCurrent,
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
    if (resendGate != null) await resendGate!.future;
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

  /// What the engine reports from `whoami`; null when it holds no session.
  SessionIdentity? engineIdentity;

  /// Holds `signedInIdentity`, as a request that uses the session does.
  Completer<void>? identityGate;

  /// Holds `logout`, as an unreachable server does.
  Completer<void>? logoutGate;

  /// Runs as `logout` starts, before any configured failure is thrown.
  void Function()? onLogout;

  /// Refuses a request naming a different session than the engine holds.
  bool refuseMismatchedLogout = false;

  @override
  Future<SessionIdentity?> signedInIdentity() async {
    await identityGate?.future;
    return engineIdentity;
  }

  @override
  Future<void> logout({
    required String serverUrl,
    required String sessionId,
  }) async {
    logoutCalls += 1;
    signedOutSessions.add(sessionId);
    onLogout?.call();
    if (refuseMismatchedLogout &&
        engineIdentity != null &&
        engineIdentity!.sessionId != sessionId) {
      throw const RelayFailure(RelayErrorCode.notSignedIn);
    }
    await logoutGate?.future;
    final failure = _failure('logout');
    if (failure != null) throw failure;
  }

  int engineSignOutCalls = 0;

  /// The session each `logout` and `signOutRunningEngine` was meant for.
  final List<String> signedOutSessions = [];

  /// Runs as `signOutRunningEngine` starts; by default the engine keeps its
  /// session, as when it can't be reached.
  void Function()? onEngineSignOut;

  /// Holds `signOutRunningEngine`, as an unreachable server does.
  Completer<void>? engineSignOutGate;

  @override
  Future<void> signOutRunningEngine({required String sessionId}) async {
    engineSignOutCalls += 1;
    signedOutSessions.add(sessionId);
    onEngineSignOut?.call();
    await engineSignOutGate?.future;
    final failure = _failure('engineSignOut');
    if (failure != null) throw failure;
  }
}

class FakeDevicesRepository implements DevicesRepository {
  List<RelayDevice> deviceList = [
    const RelayDevice(
      id: 'device-1',
      platform: 'android',
      name: 'This phone',
      current: true,
    ),
    RelayDevice(
      id: 'device-2',
      platform: 'ios',
      name: 'Old iPhone',
      createdAt: DateTime.utc(2020, 1, 2, 12),
      lastSeenAt: DateTime.utc(2020, 3, 3, 12),
    ),
  ];
  final Map<String, RelayFailure> failures = {};
  Completer<void>? gate;
  int revokeCalls = 0;
  String? revokedDeviceId;

  @override
  Future<List<RelayDevice>> list() async {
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

  /// The details saved on this device; null when nothing is saved.
  Me? saved;
  RelayFailure? savedFailure;

  @override
  Future<Me?> cachedMe() async {
    final failure = savedFailure;
    if (failure != null) throw failure;
    return saved;
  }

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
