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
/// It serves one account only. The engine answers for whoever is signed in
/// when it is asked, so [isCurrentAccount] is checked before and after every
/// call: the same [userId] on another server is another account.
class BridgeProfileRepository implements ProfileRepository {
  BridgeProfileRepository({
    required this.userId,
    required this.isCurrentAccount,
  });

  final String? userId;

  /// Whether the account this repository was built for is still signed in.
  final bool Function() isCurrentAccount;

  bool get _ownsAccount => userId != null && isCurrentAccount();

  @override
  Future<Me?> cachedMe() async {
    if (!_ownsAccount) return null;
    final dto = await guardBridgeCall(
      bridge_account.accountMeCached,
      unwrapBridgeError: _unwrapBridgeError,
    );
    return dto != null && _owns(dto) ? _me(dto) : null;
  }

  @override
  Future<Me> me() async {
    if (!_ownsAccount) throw const RelayFailure(RelayErrorCode.notSignedIn);
    final dto = await guardBridgeCall(
      bridge_account.accountMe,
      unwrapBridgeError: _unwrapBridgeError,
    );
    if (!_owns(dto)) throw const RelayFailure(RelayErrorCode.notSignedIn);
    return _me(dto);
  }

  bool _owns(bridge_account.Me dto) => _ownsAccount && dto.userId == userId;

  static Me _me(bridge_account.Me dto) =>
      Me(userId: dto.userId, handle: dto.handle, email: dto.email);
}
