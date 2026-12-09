import 'package:flutter_riverpod/flutter_riverpod.dart';

import '../features/chat/data/chat_repository.dart';

/// Whether this build may no longer talk to the server: the engine stopped on
/// close code `4003`, so every route blocks on `/update-required` (UID-022,
/// design/12 §3). It stays set for the rest of the run; only an updated build
/// is accepted again.
final updateRequiredProvider = NotifierProvider<UpdateRequiredController, bool>(
  UpdateRequiredController.new,
);

/// Latches the engine's update-required phase, so a later state cannot clear
/// the block.
class UpdateRequiredController extends Notifier<bool> {
  @override
  bool build() {
    final repository = ref.watch(chatRepositoryProvider);
    try {
      final subscription = repository.watchConnection().listen(
        (phase) {
          if (phase == ConnectionPhase.updateRequired) state = true;
        },
        // A failing stream says nothing about the server's version.
        onError: (Object _) {},
      );
      ref.onDispose(subscription.cancel);
    } on UnimplementedError {
      // The engine is not wired yet, so nothing can require an update.
    }
    return false;
  }
}
