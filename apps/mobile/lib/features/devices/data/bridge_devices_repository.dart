import '../../../bridge/generated/api.dart' as bridge;
import '../../../bridge/generated/api/account.dart' as bridge_account;
import '../../../core/errors/bridge_error_mapper.dart';
import 'device_models.dart';
import 'devices_repository.dart';

BridgeErrorFields? _unwrapBridgeError(Object error) {
  if (error is bridge.BridgeError) {
    return (code: error.code, message: error.message);
  }
  return null;
}

/// Bridge-backed [DevicesRepository] mapping generated FFI DTOs to immutable
/// feature models (UIA-015, UIA-018).
class BridgeDevicesRepository implements DevicesRepository {
  const BridgeDevicesRepository();

  @override
  Future<List<RelayDevice>> list() async {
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
  Future<void> revoke(String deviceId) {
    return guardBridgeCall(
      () => bridge_account.accountRevokeDevice(id: deviceId),
      unwrapBridgeError: _unwrapBridgeError,
    );
  }
}
