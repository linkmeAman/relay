import '../../../bridge/generated/api.dart' as bridge;
import '../../../bridge/generated/api/account.dart' as bridge_account;
import '../../../core/errors/bridge_error_mapper.dart';
import 'account_models.dart';
import 'account_repository.dart';

BridgeErrorFields? _unwrapBridgeError(Object error) {
  if (error is bridge.BridgeError) {
    return (code: error.code, message: error.message);
  }
  return null;
}

/// Bridge-backed [AccountRepository] mapping generated FFI DTOs to immutable
/// feature models (UIA-015, UIA-018).
class BridgeAccountRepository implements AccountRepository {
  const BridgeAccountRepository();

  @override
  Future<AccountIdentity> whoami() async {
    final dto = await guardBridgeCall(
      bridge_account.accountWhoami,
      unwrapBridgeError: _unwrapBridgeError,
    );
    return AccountIdentity(
      userId: dto.userId,
      deviceId: dto.deviceId,
      sessionId: dto.sessionId,
    );
  }

  @override
  Future<List<RelayDevice>> devices() async {
    final dtos = await guardBridgeCall(
      bridge_account.accountListDevices,
      unwrapBridgeError: _unwrapBridgeError,
    );
    return dtos
        .map(
          (dto) => RelayDevice(
            id: dto.id,
            platform: dto.platform,
            name: dto.name,
            createdAt: DateTime.tryParse(dto.createdAt),
            lastSeenAt: dto.lastSeenAt != null
                ? DateTime.tryParse(dto.lastSeenAt!)
                : null,
            current: dto.current,
          ),
        )
        .toList(growable: false);
  }

  @override
  Future<void> revokeDevice(String deviceId) {
    return guardBridgeCall(
      () => bridge_account.accountRevokeDevice(id: deviceId),
      unwrapBridgeError: _unwrapBridgeError,
    );
  }

  @override
  Future<UserLookup> lookup(String handle) async {
    final dto = await guardBridgeCall(
      () => bridge_account.accountLookup(handle: handle),
      unwrapBridgeError: _unwrapBridgeError,
    );
    return UserLookup(userId: dto.userId, handle: dto.handle);
  }
}
