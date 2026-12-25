import '../../../bridge/generated/api.dart' as bridge;
import '../../../bridge/generated/api/account.dart' as bridge_account;
import '../../../core/errors/bridge_error_mapper.dart';
import '../../../core/errors/relay_failure.dart';
import 'profile_models.dart';
import 'profile_repository.dart';

BridgeErrorFields? _unwrapBridgeError(Object error) {
  if (error is bridge.BridgeError) {
    return (code: error.code, message: error.message);
  }
  return null;
}

/// Bridge-backed [ProfileRepository] over `account_me_cached` and `account_me`
/// (UIA-015, UIA-018, ADR-031).
///
/// It serves the account [userId] only: details of any other user are never
/// returned, and without a signed-in user the engine is not asked.
class BridgeProfileRepository implements ProfileRepository {
  BridgeProfileRepository({required this.userId});

  final String? userId;

  @override
  Future<Me?> cachedMe() async {
    if (userId == null) return null;
    final dto = await guardBridgeCall(
      bridge_account.accountMeCached,
      unwrapBridgeError: _unwrapBridgeError,
    );
    return dto == null || dto.userId != userId ? null : _me(dto);
  }

  @override
  Future<Me> me() async {
    if (userId == null) throw const RelayFailure(RelayErrorCode.notSignedIn);
    final dto = await guardBridgeCall(
      bridge_account.accountMe,
      unwrapBridgeError: _unwrapBridgeError,
    );
    if (dto.userId != userId) {
      throw const RelayFailure(RelayErrorCode.notSignedIn);
    }
    return _me(dto);
  }

  static Me _me(bridge_account.Me dto) =>
      Me(userId: dto.userId, handle: dto.handle, email: dto.email);
}
