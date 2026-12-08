import 'package:flutter_riverpod/flutter_riverpod.dart';

import 'chat_models.dart';

/// Chat data as the screens need it. Until a later task wires the Rust engine,
/// the default provider throws [UnimplementedError] and the Chats tab shows a
/// friendly "coming soon" state instead of crashing (UID-017).
final chatRepositoryProvider = Provider<ChatRepository>(
  (ref) => const UnimplementedChatRepository(),
);

abstract class ChatRepository {
  /// Conversations ordered by last activity, newest first.
  Stream<List<ConversationSummary>> watchConversations();

  /// Opens (or finds) the direct conversation with [handle].
  Future<ConversationSummary> openDirect(String handle);

  /// The newest page of messages, newest first.
  Stream<List<ChatMessage>> watchMessages(String conversationId);

  /// Fetches one page older than the oldest message shown (UIA-029).
  Future<void> loadOlder(String conversationId);

  Future<void> send(String conversationId, String text);

  Future<void> retry(String conversationId, String clientMessageId);

  /// Whether the engine is online (drives the connecting banner, UID-018).
  Stream<bool> watchConnected();

  /// Whether [handle] belongs to the signed-in account, so the new chat form can
  /// block chatting with yourself inline. The account's own handle is not
  /// available to this feature any other way without importing another feature
  /// (UIA-010).
  Future<bool> isSelf(String handle);
}

/// The placeholder used until the engine is connected to the app.
class UnimplementedChatRepository implements ChatRepository {
  const UnimplementedChatRepository();

  Never _unavailable() =>
      throw UnimplementedError('the chat engine is not connected yet');

  @override
  Stream<List<ConversationSummary>> watchConversations() => _unavailable();

  @override
  Future<ConversationSummary> openDirect(String handle) => _unavailable();

  @override
  Stream<List<ChatMessage>> watchMessages(String conversationId) =>
      _unavailable();

  @override
  Future<void> loadOlder(String conversationId) => _unavailable();

  @override
  Future<void> send(String conversationId, String text) => _unavailable();

  @override
  Future<void> retry(String conversationId, String clientMessageId) =>
      _unavailable();

  @override
  Stream<bool> watchConnected() => _unavailable();

  @override
  Future<bool> isSelf(String handle) => _unavailable();
}
