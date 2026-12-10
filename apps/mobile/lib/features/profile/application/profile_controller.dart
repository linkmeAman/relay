import 'package:flutter_riverpod/flutter_riverpod.dart';

import '../data/profile_models.dart';
import '../data/profile_repository.dart';

final profileControllerProvider =
    AsyncNotifierProvider.autoDispose<ProfileController, Me>(
      ProfileController.new,
      retry: (retryCount, error) => null,
    );

/// Loads the signed-in account for the You hub (`design/15` §1, UIA-039
/// states via AsyncValue).
class ProfileController extends AsyncNotifier<Me> {
  @override
  Future<Me> build() {
    ref.watch(profileRepositoryProvider);
    return ref.read(profileRepositoryProvider).me();
  }
}
