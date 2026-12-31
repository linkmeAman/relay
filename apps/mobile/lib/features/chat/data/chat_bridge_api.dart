import 'dart:async';

import '../../../bridge/generated/api/account.dart' as bridge_account;
import '../../../bridge/generated/api/chat.dart' as bridge_chat;
import '../../../bridge/generated/api/draft.dart' as bridge_draft;

/// Seam over the generated chat and account bridge calls, so the chat
/// repository can be tested without `RustLib` (UIA-015, UIA-018).
abstract class ChatBridgeApi {
  /// Supplies the private storage directory and exactly 32 key bytes; the call
  /// is idempotent for the same pair (CE-020).
  Future<void> configure({required String dataDir, required List<int> dbKey});

  /// Storage open/recovery outcome for the active signed-in store (CE-025).
  Future<bridge_chat.ChatOpenOutcome> openOutcome();

  Future<List<bridge_chat.ChatSummary>> conversations();

  /// One local conversation summary; null when it isn't stored.
  Future<bridge_chat.ChatSummary?> conversation(String conversationId);

  /// Records what the user read: moves the local read cursor forward only
  /// (ADR-032 §3) and leads to a read receipt for the peer (ADR-053 §3).
  Future<void> markRead({
    required String conversationId,
    required BigInt upToSequence,
  });

  Future<void> refreshConversations();

  Future<bridge_chat.SavedMessages> savedMessages({
    String? conversationId,
    String? query,
  });
  Future<bridge_chat.SaveMessageOutcome> saveMessage(
    String conversationId,
    String messageId,
  );
  Future<void> unsaveMessage(String messageId);
  Future<bridge_chat.LoadSavedMessageOutcome> loadSavedMessage(
    String conversationId,
    String messageId,
  );
  Future<List<bridge_chat.ChatMessageV2>?> messagesBackTo(
    String conversationId,
    String messageId,
  );

  Future<String> openDirect(String handle);

  Future<List<bridge_chat.ChatMessageV2>> messages({
    required String conversationId,
    BigInt? before,
    required int limit,
  });

  Future<String> send({required String conversationId, required String body});

  /// The three calls for the unsent text of a chat (ADR-061); see
  /// `ChatRepository` for what their answers mean.
  Future<bridge_draft.OpenedDraft> openDraft(String conversationId);

  Future<bridge_draft.DraftSaveResult> saveDraft({
    required String conversationId,
    required BigInt ticket,
    required String text,
    required bool leaving,
  });

  Future<bridge_draft.DraftSendResult> sendDraft({
    required String conversationId,
    required BigInt ticket,
    required String sendId,
    required String text,
  });

  Future<List<bridge_chat.PendingMessage>> pending(String conversationId);

  Future<void> retry({
    required String conversationId,
    required String clientMessageId,
  });

  /// Deletes a failed send; anything else fails with `invalid_input`
  /// (ADR-032 §3).
  Future<void> discard({
    required String conversationId,
    required String clientMessageId,
  });

  /// Bounded chat invalidations until the listener goes away.
  Stream<bridge_chat.ChatChangeEvent> changes();

  /// The current sync state, then every change.
  Stream<bridge_chat.ChatSyncState> states();

  /// Restarts sync after the engine stopped as `replaced` or
  /// `connection_failed` (ADR-040, ADR-042).
  Future<void> reconnect();

  /// The signed-in account's own user id.
  Future<String> currentUserId();

  /// Resolves [handle] to its user id, failing with `not_found` when no
  /// account holds it.
  Future<String> lookupUserId(String handle);

  /// The signed-in account's handle from the engine's encrypted cache, with
  /// no network call; null before the first `/v1/me` (ADR-031).
  Future<String?> cachedMyHandle();

  /// Reads `/v1/me` and refreshes the engine's cache; a changed value emits a
  /// `me` change (ADR-031).
  Future<String> refreshMyHandle();
}

/// Default [ChatBridgeApi] over the generated `flutter_rust_bridge` functions.
class FrbChatBridgeApi implements ChatBridgeApi {
  const FrbChatBridgeApi();

  @override
  Future<void> configure({required String dataDir, required List<int> dbKey}) {
    return bridge_chat.chatConfigure(dataDir: dataDir, dbKey: dbKey);
  }

  @override
  Future<bridge_chat.ChatOpenOutcome> openOutcome() {
    return bridge_chat.chatOpenOutcome();
  }

  @override
  Future<List<bridge_chat.ChatSummary>> conversations() {
    return bridge_chat.chatConversations();
  }

  @override
  Future<bridge_chat.ChatSummary?> conversation(String conversationId) {
    return bridge_chat.chatConversation(conversationId: conversationId);
  }

  @override
  Future<void> markRead({
    required String conversationId,
    required BigInt upToSequence,
  }) {
    return bridge_chat.chatMarkRead(
      conversationId: conversationId,
      upToSequence: upToSequence,
    );
  }

  @override
  Future<void> refreshConversations() {
    return bridge_chat.chatRefreshConversations();
  }

  @override
  Future<String> openDirect(String handle) {
    return bridge_chat.chatOpenDirect(handle: handle);
  }

  @override
  Future<bridge_chat.SavedMessages> savedMessages({
    String? conversationId,
    String? query,
  }) => bridge_chat.savedMessages(conversationId: conversationId, query: query);

  @override
  Future<bridge_chat.SaveMessageOutcome> saveMessage(
    String conversationId,
    String messageId,
  ) => bridge_chat.saveMessage(
    conversationId: conversationId,
    messageId: messageId,
  );

  @override
  Future<void> unsaveMessage(String messageId) =>
      bridge_chat.unsaveMessage(messageId: messageId);

  @override
  Future<bridge_chat.LoadSavedMessageOutcome> loadSavedMessage(
    String conversationId,
    String messageId,
  ) => bridge_chat.loadSavedMessage(
    conversationId: conversationId,
    messageId: messageId,
  );

  @override
  Future<List<bridge_chat.ChatMessageV2>?> messagesBackTo(
    String conversationId,
    String messageId,
  ) => bridge_chat.messagesBackTo(
    conversationId: conversationId,
    messageId: messageId,
  );

  @override
  Future<List<bridge_chat.ChatMessageV2>> messages({
    required String conversationId,
    BigInt? before,
    required int limit,
  }) {
    return bridge_chat.chatMessagesV2(
      conversationId: conversationId,
      before: before,
      limit: limit,
    );
  }

  @override
  Future<String> send({required String conversationId, required String body}) {
    return bridge_chat.chatSend(conversationId: conversationId, body: body);
  }

  @override
  Future<bridge_draft.OpenedDraft> openDraft(String conversationId) {
    return bridge_draft.draftOpen(conversationId: conversationId);
  }

  @override
  Future<bridge_draft.DraftSaveResult> saveDraft({
    required String conversationId,
    required BigInt ticket,
    required String text,
    required bool leaving,
  }) {
    return bridge_draft.draftSave(
      conversationId: conversationId,
      ticket: ticket,
      text: text,
      leaving: leaving,
    );
  }

  @override
  Future<bridge_draft.DraftSendResult> sendDraft({
    required String conversationId,
    required BigInt ticket,
    required String sendId,
    required String text,
  }) {
    return bridge_draft.draftSend(
      conversationId: conversationId,
      ticket: ticket,
      sendId: sendId,
      text: text,
    );
  }

  @override
  Future<List<bridge_chat.PendingMessage>> pending(String conversationId) {
    return bridge_chat.chatPending(conversationId: conversationId);
  }

  @override
  Future<void> retry({
    required String conversationId,
    required String clientMessageId,
  }) {
    return bridge_chat.chatRetry(
      conversationId: conversationId,
      clientMessageId: clientMessageId,
    );
  }

  @override
  Future<void> discard({
    required String conversationId,
    required String clientMessageId,
  }) {
    return bridge_chat.chatDiscard(
      conversationId: conversationId,
      clientMessageId: clientMessageId,
    );
  }

  @override
  Stream<bridge_chat.ChatChangeEvent> changes() {
    return bridge_chat.chatChangesStream();
  }

  @override
  Stream<bridge_chat.ChatSyncState> states() {
    return bridge_chat.chatStateStream();
  }

  @override
  Future<void> reconnect() {
    return bridge_chat.chatReconnect();
  }

  @override
  Future<String> currentUserId() async {
    final identity = await bridge_account.accountWhoami();
    return identity.userId;
  }

  @override
  Future<String> lookupUserId(String handle) async {
    final user = await bridge_account.accountLookup(handle: handle);
    return user.userId;
  }

  @override
  Future<String?> cachedMyHandle() async {
    final me = await bridge_account.accountMeCached();
    return me?.handle;
  }

  @override
  Future<String> refreshMyHandle() async {
    final me = await bridge_account.accountMe();
    return me.handle;
  }
}
