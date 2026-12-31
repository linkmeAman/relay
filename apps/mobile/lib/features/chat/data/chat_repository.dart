import 'package:flutter_riverpod/flutter_riverpod.dart';

import 'chat_models.dart';
import 'draft_models.dart';

/// Chat data as the screens need it. `main.dart` binds the bridge-backed
/// implementation over the Rust engine; this default stays a placeholder so the
/// provider can be read before composition and widget tests can override it
/// (UIA-015, UID-017).
final chatRepositoryProvider = Provider<ChatRepository>(
  (ref) => const UnimplementedChatRepository(),
);

/// What the engine can do right now (UID-018, UID-022): `updateRequired` is the
/// server's close 4003, which blocks the app on the update screen.
/// `serverUpdateNeeded` is the engine's `reset_required`: the server can't
/// name the head a resync needs, so syncing waits for a server update while
/// local data stays as it is (ADR-029). `replaced` is the server's close 4012:
/// a newer connection of this device took over, so the engine stopped while
/// keeping the session; only [ChatRepository.reconnect] or a resume restarts it
/// (ADR-040). `connectionFailed` is the same kind of stop after the server
/// rejected three connections that used a refreshed token: the session is kept
/// and only a retry or a resume tries again (ADR-042, UID-023).
enum ConnectionPhase {
  live,
  connecting,
  updating,
  offline,
  updateRequired,
  serverUpdateNeeded,
  replaced,
  connectionFailed,
}

abstract class ChatRepository {
  /// Conversations ordered by last activity, newest first.
  Stream<List<ConversationSummary>> watchConversations();

  /// Opens (or finds) the direct conversation with [handle].
  Future<ConversationSummary> openDirect(String handle);

  /// One stored conversation, or null when this device doesn't hold it
  /// (ADR-032 §3).
  Future<ConversationSummary?> conversation(String conversationId);

  /// One stored conversation now and again whenever the chat list changed;
  /// null while this device doesn't hold it. It only reads what the phone has
  /// and never asks the server. The preview can be behind: a pending send
  /// alone is no change here. Once it has answered, a read that fails changes
  /// nothing: the last answer stands until the next change.
  Stream<ConversationSummary?> watchConversation(String conversationId);

  /// Records that the user read up to [upToSequence]. The local read cursor
  /// never moves backwards (ADR-032 §3); the engine also reports the position
  /// to the server, so the peer gets a read receipt (ADR-053 §3).
  Future<void> markRead(String conversationId, int upToSequence);

  /// The loaded window of messages, newest first, with pending sends on top.
  /// A failed history read keeps what is already loaded and reports the
  /// failure in [MessageWindow.historyFailure] (UID-017, ADR-010).
  Stream<MessageWindow> watchMessages(String conversationId);

  /// Fetches a page older than [beforeSequence], or the normal window when
  /// no cursor is given (UIA-029).
  Future<void> loadOlder(String conversationId, {int? beforeSequence});

  Future<void> send(String conversationId, String text);

  /// Makes the caller the only owner of this chat's unsent text and hands it
  /// the text (ADR-061). The owner waits for each answer before its next open,
  /// save or send. A failure throws and leaves the owner before it in place.
  Future<OpenedDraft> openDraft(String conversationId);

  /// Keeps [text] as typed; blank text removes the stored one. [leaving] marks
  /// the last save before the chat is left, which the chat list hears of.
  ///
  /// After a failure, which is thrown, nobody knows whether the text is stored:
  /// tell the user and save again with the next change.
  Future<DraftSaveResult> saveDraft(
    String conversationId, {
    required BigInt ticket,
    required String text,
    bool leaving = false,
  });

  /// Sends [text], passed as typed, under [sendId], the id the last answer
  /// named. It never throws: a failure is one of the results.
  Future<DraftSendResult> sendDraft(
    String conversationId, {
    required BigInt ticket,
    required String sendId,
    required String text,
  });

  Future<void> retry(String conversationId, String clientMessageId);

  /// Deletes a failed send from this device (UID-020). A queued send or a
  /// confirmed message is refused with an `invalid_input` failure and stays
  /// (ADR-032 §3).
  Future<void> discard(String conversationId, String clientMessageId);

  /// What the engine can do now: `live`, `connecting`, `updating`, `offline`,
  /// `updateRequired`, `serverUpdateNeeded`, `replaced` or `connectionFailed`
  /// (UID-018, UID-022, UID-023, ADR-029, ADR-040, ADR-042).
  Stream<ConnectionPhase> watchConnection();

  /// Reconnects after `replaced` or retries after `connectionFailed` with the
  /// same session; nothing else restarts such an engine (ADR-040, ADR-042).
  Future<void> reconnect();

  /// Whether [handle] belongs to the signed-in account, so the new chat form can
  /// block chatting with yourself inline. The account's own handle is not
  /// available to this feature any other way without importing another feature
  /// (UIA-010).
  Future<bool> isSelf(String handle);

  /// Looks [handle] up: another account, the signed-in one, or nobody. Any
  /// other failure is thrown as a `RelayFailure` (`design/14` §2).
  Future<UserLookupResult> lookup(String handle);

  /// The signed-in account's own handle: the engine's cached value first,
  /// then again after every `me` change, which a refresh of `/v1/me` emits
  /// when the value changed (ADR-031). Null until the engine has cached it;
  /// the app keeps no copy of its own (UIA-028).
  Stream<String?> watchMyHandle();

  /// Returns the storage open/recovery outcome for the active signed-in store
  /// (CE-025).
  Future<StorageOpenOutcome> openOutcome();

  /// Whether the current store failed to open in a way that permits reset.
  Future<bool> canResetLocalData();

  /// Completes a confirmed reset for the account that owns this repository.
  Future<void> resetLocalData();

  /// Marks any recovery notice for the current store open as dismissed so it
  /// is only surfaced once (CE-025).
  void dismissRecoveryNotice();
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
  Future<ConversationSummary?> conversation(String conversationId) =>
      _unavailable();

  @override
  Stream<ConversationSummary?> watchConversation(String conversationId) =>
      _unavailable();

  @override
  Future<void> markRead(String conversationId, int upToSequence) =>
      _unavailable();

  @override
  Stream<MessageWindow> watchMessages(String conversationId) => _unavailable();

  @override
  Future<void> loadOlder(String conversationId, {int? beforeSequence}) =>
      _unavailable();

  @override
  Future<void> send(String conversationId, String text) => _unavailable();

  @override
  Future<OpenedDraft> openDraft(String conversationId) => _unavailable();

  @override
  Future<DraftSaveResult> saveDraft(
    String conversationId, {
    required BigInt ticket,
    required String text,
    bool leaving = false,
  }) => _unavailable();

  @override
  Future<DraftSendResult> sendDraft(
    String conversationId, {
    required BigInt ticket,
    required String sendId,
    required String text,
  }) => _unavailable();

  @override
  Future<void> retry(String conversationId, String clientMessageId) =>
      _unavailable();

  @override
  Future<void> discard(String conversationId, String clientMessageId) =>
      _unavailable();

  @override
  Stream<ConnectionPhase> watchConnection() => _unavailable();

  @override
  Future<void> reconnect() => _unavailable();

  @override
  Future<bool> isSelf(String handle) => _unavailable();

  @override
  Future<UserLookupResult> lookup(String handle) => _unavailable();

  @override
  Stream<String?> watchMyHandle() => _unavailable();

  @override
  Future<StorageOpenOutcome> openOutcome() => _unavailable();

  @override
  Future<bool> canResetLocalData() => _unavailable();

  @override
  Future<void> resetLocalData() => _unavailable();

  @override
  void dismissRecoveryNotice() {}
}
