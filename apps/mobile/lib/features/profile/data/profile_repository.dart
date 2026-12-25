import 'package:flutter_riverpod/flutter_riverpod.dart';

import 'profile_models.dart';

/// One signed-in account's profile (`design/15` §1), backed by the engine.
abstract class ProfileRepository {
  /// The details saved on this device, without a network call; null when
  /// none are saved for this account.
  Future<Me?> cachedMe();

  /// The details as the server has them now; the engine saves them.
  Future<Me> me();
}

final profileRepositoryProvider = Provider<ProfileRepository>(
  (ref) => throw UnimplementedError(
    'ProfileRepository is provided by the bridge adapter',
  ),
);
