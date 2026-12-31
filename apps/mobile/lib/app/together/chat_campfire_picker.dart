import '../../features/campfire/application/campfire_share.dart';
import '../../features/campfire/data/campfire_repository.dart';
import '../../features/chat/data/chat_repository.dart';

/// The chats that a solved puzzle can be shared in, and the sending.
class ChatCampfirePicker implements CampfireChatPicker {
  const ChatCampfirePicker({required this.repository, required this.games});

  final ChatRepository repository;
  final CampfireRepository games;

  @override
  Future<List<CampfireChat>> chats() async {
    final chats = await repository.watchConversations().first;
    return [
      for (final chat in chats)
        if (!chat.peerDeleted &&
            chat.contactState?.blockedByMe != true &&
            chat.contactState?.endedByMe != true)
          (id: chat.id, name: '@${chat.peerHandle}'),
    ];
  }

  @override
  Future<void> share(String chatId, String puzzleId) async =>
      repository.send(chatId, await games.shareText(puzzleId));
}
