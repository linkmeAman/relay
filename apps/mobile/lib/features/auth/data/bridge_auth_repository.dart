import '../../../bridge/generated/api.dart' as bridge;
import '../../../bridge/generated/api/account.dart' as bridge_account;
import '../../../core/errors/bridge_error_mapper.dart';
import '../../../core/errors/relay_failure.dart';
import '../../../services/engine/engine_service.dart';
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
  const BridgeAuthRepository({required EngineService engineService})
    : this._(engineService);

  const BridgeAuthRepository._(this._engineService);

  final EngineService _engineService;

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
  }) async {
    await _engineService.ensureStarted(serverUrl);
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
  Future<void> logout({required String serverUrl}) async {
    await _engineService.ensureStarted(serverUrl);
    await guardBridgeCall(
      () => bridge_account.accountLogout(),
      unwrapBridgeError: _unwrapBridgeError,
    );
  }
}
