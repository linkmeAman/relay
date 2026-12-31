import '../../../core/errors/relay_failure.dart';
import '../domain/message_card.dart';

/// Who sent the newest item a chat-list row previews (ADR-032 §2).
enum PreviewKind {
  /// The conversation has no messages yet.
  none,

  /// The signed-in account sent it, pending or confirmed.
  self,

  /// The other participant sent it.
  peer,

  /// The newest message was deleted by its sender (ADR-022).
  parked,
}

/// Delivery state of the newest item a chat-list row previews (ADR-032 §2).
enum PreviewState { none, pending, failed, sent }

/// Who has stopped contact on a direct conversation, and whether the server
/// lets the caller block (ADR-063) and report (ADR-072).
class ContactState {
  const ContactState({
    required this.blockedByMe,
    required this.endedByMe,
    required this.canBlock,
    this.canReport = false,
  });

  final bool blockedByMe;
  final bool endedByMe;
  final bool canBlock;
  final bool canReport;

  @override
  bool operator ==(Object other) =>
      other is ContactState &&
      other.blockedByMe == blockedByMe &&
      other.endedByMe == endedByMe &&
      other.canBlock == canBlock &&
      other.canReport == canReport;

  @override
  int get hashCode => Object.hash(blockedByMe, endedByMe, canBlock, canReport);
}

/// One-to-one conversation as the chat list shows it (UIA-018, UID-019,
/// ADR-032 §2).
class ConversationSummary {
  const ConversationSummary({
    required this.id,
    this.peerUserId = '',
    required this.peerHandle,
    this.peerDeleted = false,
    required this.lastActivityAt,
    this.startedAt,
    this.lastMessagePreview,
    this.previewKind = PreviewKind.none,
    this.previewState = PreviewState.none,
    this.unreadCount = 0,
    this.lastSequence = 0,
    this.lastReadSequence = 0,
    this.draftPreview,
    this.contactState,
    this.lastMessageCard,
  });

  final String id;
  final String peerUserId;
  final String peerHandle;
  final bool peerDeleted;
  final DateTime lastActivityAt;

  /// When the server created the chat, in UTC; null while this device has not
  /// learned it. No other time stands in for it.
  final DateTime? startedAt;

  /// Whitespace-collapsed body of the newest item, at most 80 characters plus
  /// an ellipsis; null when the conversation is empty or the newest is parked.
  final String? lastMessagePreview;
  final PreviewKind previewKind;
  final PreviewState previewState;

  /// Peer messages after [lastReadSequence], capped at 999. Counted on this
  /// device only until receipts land (ADR-016, ADR-032 §6).
  final int unreadCount;

  /// Newest confirmed sequence in the conversation.
  final int lastSequence;

  /// Local read cursor; a chat captures it on open to place the "New
  /// messages" divider (ADR-032 §2).
  final int lastReadSequence;

  /// Unsent text, cut like [lastMessagePreview]. The engine names it only when
  /// the row shows it in place of [lastMessagePreview] (ADR-061).
  final String? draftPreview;

  /// Contact-stop state confirmed by the server; null when the server predates
  /// contact stops (ADR-063).
  final ContactState? contactState;

  /// The card the newest item stands for (ADR-075); [lastMessagePreview] then
  /// holds its text.
  final MessageCard? lastMessageCard;
}

/// Delivery state of a message, matching the receipt model (UID-019, UID-020).
enum ChatMessageStatus { pending, sent, delivered, read, failed }

/// One message in a conversation timeline.
class ChatMessage {
  const ChatMessage({
    required this.id,
    required this.clientMessageId,
    required this.conversationId,
    required this.senderIsMe,
    required this.sentAt,
    this.text,
    this.sequence,
    this.status = ChatMessageStatus.pending,
    this.parked = false,
    this.saved = false,
    this.card,
  });

  final String id;
  final String clientMessageId;
  final String conversationId;
  final bool senderIsMe;

  /// Null once the sender's message has been parked (ADR-022).
  final String? text;
  final DateTime sentAt;

  /// Conversation sequence once the server has accepted it.
  final int? sequence;
  final ChatMessageStatus status;

  /// True when the sender deleted the message; everyone sees a placeholder.
  final bool parked;

  /// Whether this message is saved on this phone (ADR-080).
  final bool saved;

  /// The card this message is shown as; null for ordinary text (ADR-075).
  final MessageCard? card;

  ChatMessage copyWith({ChatMessageStatus? status, int? sequence}) {
    return ChatMessage(
      id: id,
      clientMessageId: clientMessageId,
      conversationId: conversationId,
      senderIsMe: senderIsMe,
      sentAt: sentAt,
      text: text,
      sequence: sequence ?? this.sequence,
      status: status ?? this.status,
      parked: parked,
      saved: saved,
      card: card,
    );
  }
}

/// What looking a username up found (`design/14` §0, §2).
sealed class UserLookupResult {
  const UserLookupResult();
}

/// Another account holds [handle].
final class UserFound extends UserLookupResult {
  const UserFound(this.handle);

  final String handle;
}

/// The handle belongs to the signed-in account.
final class UserIsSelf extends UserLookupResult {
  const UserIsSelf();
}

/// No account holds the handle.
final class UserNotFound extends UserLookupResult {
  const UserNotFound();
}

/// One emission of a conversation timeline (UID-017, ADR-010): the messages,
/// newest first, plus [historyFailure] when the engine could not complete a
/// history read. Pending sends and the history loaded so far still render,
/// so a failed backfill is a non-blocking notice, never an error screen.
class MessageWindow {
  const MessageWindow(this.messages, {this.historyFailure});

  final List<ChatMessage> messages;

  /// Why the last history read failed; null when it succeeded. Only history
  /// reads land here: a failed pending read still fails the stream.
  final RelayFailure? historyFailure;
}

/// Whether opening the local encrypted chat store required rebuilding the
/// synced cache and whether any undecodable pending sends were left in the
/// retained `.corrupt` backup (CE-025).
class StorageOpenOutcome {
  const StorageOpenOutcome({
    required this.recovered,
    this.pendingRestored = 0,
    this.pendingLost = 0,
  });

  const StorageOpenOutcome.opened()
    : recovered = false,
      pendingRestored = 0,
      pendingLost = 0;

  final bool recovered;
  final int pendingRestored;
  final int pendingLost;

  @override
  bool operator ==(Object other) =>
      other is StorageOpenOutcome &&
      other.recovered == recovered &&
      other.pendingRestored == pendingRestored &&
      other.pendingLost == pendingLost;

  @override
  int get hashCode => Object.hash(recovered, pendingRestored, pendingLost);
}
