import 'package:flutter_riverpod/flutter_riverpod.dart';

import 'profile_models.dart';

/// The signed-in account's profile (`design/15` §1), backed by the engine.
abstract class ProfileRepository {
  Future<Me> me();
}

final profileRepositoryProvider = Provider<ProfileRepository>(
  (ref) => throw UnimplementedError(
    'ProfileRepository is provided by the bridge adapter',
  ),
);
