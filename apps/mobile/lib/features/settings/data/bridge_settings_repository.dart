import '../../../bridge/generated/api.dart' as bridge;
import '../../../bridge/generated/api/account.dart' as bridge_account;
import '../../../core/errors/bridge_error_mapper.dart';
import 'settings_models.dart';
import 'settings_repository.dart';

BridgeErrorFields? _unwrapBridgeError(Object error) {
  if (error is bridge.BridgeError) {
    return (code: error.code, message: error.message);
  }
  return null;
}

/// Bridge-backed [SettingsRepository] over `account_whoami` (UIA-015,
/// UIA-018).
class BridgeSettingsRepository implements SettingsRepository {
  const BridgeSettingsRepository();

  @override
  Future<TechnicalDetails> technicalDetails() async {
    final dto = await guardBridgeCall(
      bridge_account.accountWhoami,
      unwrapBridgeError: _unwrapBridgeError,
    );
    return TechnicalDetails(
      userId: dto.userId,
      deviceId: dto.deviceId,
      sessionId: dto.sessionId,
    );
  }
}
