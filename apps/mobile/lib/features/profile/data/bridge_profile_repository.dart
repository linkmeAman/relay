import '../../../bridge/generated/api.dart' as bridge;
import '../../../bridge/generated/api/account.dart' as bridge_account;
import '../../../core/errors/bridge_error_mapper.dart';
import 'profile_models.dart';
import 'profile_repository.dart';

BridgeErrorFields? _unwrapBridgeError(Object error) {
  if (error is bridge.BridgeError) {
    return (code: error.code, message: error.message);
  }
  return null;
}

/// Bridge-backed [ProfileRepository] over `account_me` (UIA-015, UIA-018).
class BridgeProfileRepository implements ProfileRepository {
  const BridgeProfileRepository();

  @override
  Future<Me> me() async {
    final dto = await guardBridgeCall(
      bridge_account.accountMe,
      unwrapBridgeError: _unwrapBridgeError,
    );
    return Me(userId: dto.userId, handle: dto.handle, email: dto.email);
  }
}
