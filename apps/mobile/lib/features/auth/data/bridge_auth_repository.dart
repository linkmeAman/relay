import '../../../bridge/generated/api.dart' as bridge;
import '../../../bridge/generated/api/account.dart' as bridge_account;
import '../../../bridge/generated/api/chat.dart' as bridge_chat;
import '../../../core/errors/bridge_error_mapper.dart';
import '../../../core/errors/relay_failure.dart';
import '../../../services/engine/engine_service.dart';
import '../../../services/local_storage/data_directory.dart';
import '../../../services/secure_storage/database_key_store.dart';
import '../../../services/secure_storage/session_store.dart';
import 'auth_repository.dart';

BridgeErrorFields? _unwrapBridgeError(Object error) {
  if (error is bridge.BridgeError) {
    return (code: error.code, message: error.message);
  }
  return null;
}

StoredSession _mapStoredSession(bridge_account.StoredSession dto) {
  return StoredSession(
    userId: dto.userId,
    deviceId: dto.deviceId,
    sessionId: dto.sessionId,
    refreshToken: dto.refreshToken,
  );
}

/// Bridge-backed [AuthRepository] delegating all account/auth calls to the
/// Rust engine via `flutter_rust_bridge` (UIA-015, UID-044).
class BridgeAuthRepository implements AuthRepository {
  const BridgeAuthRepository({
    required EngineService engineService,
    required DatabaseKeyStore keyStore,
    DataDirectory dataDirectory = applicationSupportDirectory,
  }) : this._(engineService, keyStore, dataDirectory);

  const BridgeAuthRepository._(
    this._engineService,
    this._keyStore,
    this._dataDirectory,
  );

  final EngineService _engineService;
  final DatabaseKeyStore _keyStore;
  final DataDirectory _dataDirectory;

  @override
  Future<void> register({
    required String serverUrl,
    required String handle,
    required String email,
    required String password,
  }) async {
    await _engineService.ensureStarted(serverUrl);
    await guardBridgeCall(
      () => bridge_account.accountRegister(
        handle: handle,
        email: email,
        password: password,
      ),
      unwrapBridgeError: _unwrapBridgeError,
    );
  }

  @override
  Future<void> verifyEmail({
    required String serverUrl,
    required String email,
    required String code,
    required String newPassword,
    String? handle,
  }) async {
    await _engineService.ensureStarted(serverUrl);
    await guardBridgeCall(
      () => bridge_account.accountVerifyEmail(
        email: email,
        code: code,
        newPassword: newPassword,
        handle: handle,
      ),
      unwrapBridgeError: _unwrapBridgeError,
    );
  }

  @override
  Future<void> resendVerification({
    required String serverUrl,
    required String email,
  }) async {
    await _engineService.ensureStarted(serverUrl);
    await guardBridgeCall(
      () => bridge_account.accountResendVerification(email: email),
      unwrapBridgeError: _unwrapBridgeError,
    );
  }

  @override
  Future<StoredSession> login({
    required String serverUrl,
    required String handle,
    required String password,
    required String platform,
    String? deviceName,
  }) async {
    await _engineService.ensureStarted(serverUrl);
    final dto = await guardBridgeCall(
      () => bridge_account.accountLogin(handle: handle, password: password),
      unwrapBridgeError: _unwrapBridgeError,
    );
    return _mapStoredSession(dto);
  }

  @override
  Future<StoredSession> restore({
    required String serverUrl,
    required StoredSession session,
    required bool Function() isCurrent,
  }) async {
    await _engineService.ensureStarted(serverUrl);
    // Each wait above and below can outlive the caller's time limit. Without
    // this, the old account could then replace the next one in the engine, or
    // its token could reach another server.
    bool wanted() =>
        isCurrent() && _engineService.currentServerUrl == serverUrl;
    await _configureStorage(wanted);
    if (!wanted()) throw const RelayFailure(RelayErrorCode.network);
    // No wait between the check and this call.
    final dto = await guardBridgeCall(
      () => bridge_account.accountRestore(
        stored: bridge_account.StoredSession(
          userId: session.userId,
          deviceId: session.deviceId,
          sessionId: session.sessionId,
          refreshToken: session.refreshToken,
        ),
      ),
      unwrapBridgeError: _unwrapBridgeError,
    );
    return _mapStoredSession(dto);
  }

  /// Tells the engine where the local database is before it restores a session:
  /// a refused restore is a sign-out, which removes the drafts first (ADR-061).
  /// A failure does not stop the restore; the chats report it when they open.
  Future<void> _configureStorage(bool Function() wanted) async {
    try {
      final dbKey = await _keyStore.readOrCreate();
      final dataDir = await _dataDirectory();
      if (!wanted()) return;
      await bridge_chat.chatConfigure(dataDir: dataDir, dbKey: dbKey);
    } on Object {
      // See above.
    }
  }

  @override
  Future<void> forgotPassword({
    required String serverUrl,
    required String email,
  }) async {
    await _engineService.ensureStarted(serverUrl);
    await guardBridgeCall(
      () => bridge_account.accountForgotPassword(email: email),
      unwrapBridgeError: _unwrapBridgeError,
    );
  }

  @override
  Future<void> resetPassword({
    required String serverUrl,
    required String email,
    required String code,
    required String newPassword,
  }) async {
    await _engineService.ensureStarted(serverUrl);
    await guardBridgeCall(
      () => bridge_account.accountResetPassword(
        email: email,
        code: code,
        newPassword: newPassword,
      ),
      unwrapBridgeError: _unwrapBridgeError,
    );
  }

  @override
  Future<SessionIdentity?> signedInIdentity() async {
    try {
      final identity = await guardBridgeCall(
        bridge_account.accountWhoami,
        unwrapBridgeError: _unwrapBridgeError,
      );
      return SessionIdentity(
        userId: identity.userId,
        deviceId: identity.deviceId,
        sessionId: identity.sessionId,
      );
    } on RelayFailure catch (failure) {
      if (failure.code == RelayErrorCode.notSignedIn) return null;
      rethrow;
    }
  }

  @override
  Future<bool> deleteAccount(String password) async {
    final result = await guardBridgeCall(
      () => bridge_account.accountDelete(password: password),
      unwrapBridgeError: _unwrapBridgeError,
    );
    return result == bridge_account.AccountDeletionResult.deleted;
  }

  @override
  Future<void> logout({
    required String serverUrl,
    required String sessionId,
  }) async {
    await _engineService.ensureStarted(serverUrl);
    await signOutRunningEngine(sessionId: sessionId);
  }

  @override
  Future<void> signOutRunningEngine({required String sessionId}) =>
      guardBridgeCall(
        () => bridge_account.accountLogout(sessionId: sessionId),
        unwrapBridgeError: _unwrapBridgeError,
      );
}
