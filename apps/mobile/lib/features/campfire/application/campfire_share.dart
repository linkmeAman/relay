import 'package:flutter_riverpod/flutter_riverpod.dart';

/// A chat that a solved puzzle can go to. [name] is ready to be shown.
typedef CampfireChat = ({String id, String name});

/// The person's chats. They belong to another feature (UIA-010), so `app/`
/// supplies this.
abstract interface class CampfireChatPicker {
  Future<List<CampfireChat>> chats();

  /// Sends the card of a solved puzzle to a chat. Throws `RelayFailure`.
  Future<void> share(String chatId, String puzzleId);
}

/// Null where nothing can be shared; the page then offers no sharing.
final campfireChatPickerProvider = Provider<CampfireChatPicker?>((ref) => null);

final campfireChatsProvider = FutureProvider.autoDispose<List<CampfireChat>>(
  (ref) async =>
      await ref.watch(campfireChatPickerProvider)?.chats() ?? const [],
  retry: (_, _) => null,
);
