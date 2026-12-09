import 'package:flutter_riverpod/flutter_riverpod.dart';

import '../data/settings_models.dart';
import '../data/settings_repository.dart';

final technicalDetailsControllerProvider =
    AsyncNotifierProvider.autoDispose<
      TechnicalDetailsController,
      TechnicalDetails
    >(TechnicalDetailsController.new, retry: (retryCount, error) => null);

/// Loads the user, device and session ids for Settings (`design/15` §3,
/// UIA-039 states via AsyncValue).
class TechnicalDetailsController extends AsyncNotifier<TechnicalDetails> {
  @override
  Future<TechnicalDetails> build() {
    ref.watch(settingsRepositoryProvider);
    return ref.read(settingsRepositoryProvider).technicalDetails();
  }
}
