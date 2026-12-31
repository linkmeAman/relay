import '../../../core/errors/relay_failure.dart';
import '../data/chat_models.dart';
import '../domain/message_card.dart';

/// Who sent the newest item a chat row previews (`design/14` §1, ADR-032 §2).
enum ChatPreviewKind { none, self, peer, parked }

/// Delivery state of the newest item a chat row previews (ADR-032 §2).
enum ChatPreviewState { none, pending, failed, sent }

/// A conversation as the chat list shows it (UIA-018, UID-019). Equal items
/// compare equal, so a row's `select()` skips rebuilds (UID-030, UIA-023).
class ConversationItem {
  const ConversationItem({
    required this.id,
    this.peerUserId = '',
    required this.peerHandle,
    this.peerDeleted = false,
    required this.lastActivityAt,
    this.startedAt,
    this.lastMessagePreview,
    this.previewKind = ChatPreviewKind.none,
    this.previewState = ChatPreviewState.none,
    this.unreadCount = 0,
    this.lastReadSequence = 0,
    this.draftPreview,
    this.contactState,
    this.lastMessageCard,
  });

  factory ConversationItem.fromData(ConversationSummary summary) {
    return ConversationItem(
      id: summary.id,
      peerUserId: summary.peerUserId,
      peerHandle: summary.peerHandle,
      peerDeleted: summary.peerDeleted,
      lastActivityAt: summary.lastActivityAt,
      startedAt: summary.startedAt,
      lastMessagePreview: summary.lastMessagePreview,
      previewKind: switch (summary.previewKind) {
        PreviewKind.none => ChatPreviewKind.none,
        PreviewKind.self => ChatPreviewKind.self,
        PreviewKind.peer => ChatPreviewKind.peer,
        PreviewKind.parked => ChatPreviewKind.parked,
      },
      previewState: switch (summary.previewState) {
        PreviewState.none => ChatPreviewState.none,
        PreviewState.pending => ChatPreviewState.pending,
        PreviewState.failed => ChatPreviewState.failed,
        PreviewState.sent => ChatPreviewState.sent,
      },
      unreadCount: summary.unreadCount,
      lastReadSequence: summary.lastReadSequence,
      draftPreview: summary.draftPreview,
      contactState: summary.contactState,
      lastMessageCard: summary.lastMessageCard,
    );
  }

  final String id;
  final String peerUserId;
  final String peerHandle;
  final bool peerDeleted;
  final DateTime lastActivityAt;

  /// When the chat was created, in UTC; null when unknown.
  final DateTime? startedAt;
  final String? lastMessagePreview;
  final ChatPreviewKind previewKind;
  final ChatPreviewState previewState;
  final int unreadCount;

  /// The local read cursor; a chat captures it once on open to place the
  /// "New messages" divider (ADR-032 §2).
  final int lastReadSequence;

  /// Unsent text that the row shows in place of [lastMessagePreview]; null when
  /// it doesn't. The engine has decided that already (ADR-061).
  final String? draftPreview;

  /// Server-confirmed contact-stop state, or null for older servers (ADR-063).
  final ContactState? contactState;

  /// The card the newest item stands for; null for ordinary text (ADR-075).
  final MessageCard? lastMessageCard;

  @override
  bool operator ==(Object other) =>
      other is ConversationItem &&
      other.id == id &&
      other.peerUserId == peerUserId &&
      other.peerHandle == peerHandle &&
      other.peerDeleted == peerDeleted &&
      other.lastActivityAt == lastActivityAt &&
      other.startedAt == startedAt &&
      other.lastMessagePreview == lastMessagePreview &&
      other.previewKind == previewKind &&
      other.previewState == previewState &&
      other.unreadCount == unreadCount &&
      other.lastReadSequence == lastReadSequence &&
      other.draftPreview == draftPreview &&
      other.contactState == contactState &&
      other.lastMessageCard == lastMessageCard;

  @override
  int get hashCode => Object.hash(
    id,
    peerUserId,
    peerHandle,
    peerDeleted,
    lastActivityAt,
    startedAt,
    lastMessagePreview,
    previewKind,
    previewState,
    unreadCount,
    lastReadSequence,
    draftPreview,
    contactState,
    lastMessageCard,
  );
}

/// Delivery state as the timeline shows it (UID-019, UID-020).
enum MessageState { pending, sent, delivered, read, failed }

/// One message as the timeline shows it. Equal items compare equal, so a
/// bubble's `select()` skips rebuilds (UID-030, UIA-023).
class MessageItem {
  const MessageItem({
    required this.id,
    required this.clientMessageId,
    required this.senderIsMe,
    required this.sentAt,
    required this.state,
    this.text,
    this.parked = false,
    this.saved = false,
    this.sequence,
    this.card,
  });

  factory MessageItem.fromData(ChatMessage message) {
    return MessageItem(
      id: message.id,
      clientMessageId: message.clientMessageId,
      senderIsMe: message.senderIsMe,
      sentAt: message.sentAt,
      state: switch (message.status) {
        ChatMessageStatus.pending => MessageState.pending,
        ChatMessageStatus.sent => MessageState.sent,
        ChatMessageStatus.delivered => MessageState.delivered,
        ChatMessageStatus.read => MessageState.read,
        ChatMessageStatus.failed => MessageState.failed,
      },
      text: message.text,
      parked: message.parked,
      saved: message.saved,
      sequence: message.sequence,
      card: message.card,
    );
  }

  final String id;
  final String clientMessageId;
  final bool senderIsMe;
  final DateTime sentAt;
  final MessageState state;
  final String? text;
  final bool parked;
  final bool saved;

  /// The conversation sequence; null while the message is pending.
  final int? sequence;

  /// The card this message is shown as; null for ordinary text (ADR-075).
  final MessageCard? card;

  @override
  bool operator ==(Object other) =>
      other is MessageItem &&
      other.id == id &&
      other.clientMessageId == clientMessageId &&
      other.senderIsMe == senderIsMe &&
      other.sentAt == sentAt &&
      other.state == state &&
      other.text == text &&
      other.parked == parked &&
      other.saved == saved &&
      other.sequence == sequence &&
      other.card == card;

  @override
  int get hashCode => Object.hash(
    id,
    clientMessageId,
    senderIsMe,
    sentAt,
    state,
    text,
    parked,
    saved,
    sequence,
    card,
  );
}

/// One emission of a chat's timeline as the screen needs it: [items] newest
/// first, and [historyFailure] when the last history read failed while the
/// loaded messages and pending sends still show (UID-017, ADR-010).
class MessageWindowItems {
  const MessageWindowItems({required this.items, this.historyFailure});

  final List<MessageItem> items;
  final RelayFailure? historyFailure;
}
