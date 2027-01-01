import 'package:flutter_riverpod/flutter_riverpod.dart';

import 'campfire_repository.dart';

/// Guest progress on this phone compared with the signed-in account.
class GuestProgress {
  const GuestProgress({
    required this.solved,
    required this.started,
    required this.newForAccount,
  });

  final int solved;
  final int started;
  final bool newForAccount;
}

/// Every call throws RelayFailure on failure.
abstract class GuestCampfireRepository {
  CampfireRepository get games;
  Future<bool> takeRecoveryNotice();
  Future<GuestProgress> progress();

  /// Saves only in the session the person agreed in. The bridge compares it with
  /// the active one under its account-switch guard, also after a wait, and
  /// writes only while that one remains current: another session, even of the
  /// same account, makes the save fail.
  Future<void> saveToAccount({
    required String serverUrl,
    required String userId,
    required String sessionId,
  });
  Future<void> clear();
}

/// Set in bootstrap. Null only where a test needs no guest play; then nothing of
/// it shows.
final guestCampfireProvider = Provider<GuestCampfireRepository?>((ref) => null);
