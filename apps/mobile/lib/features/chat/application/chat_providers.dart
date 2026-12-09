import 'dart:async';

import 'package:flutter_riverpod/flutter_riverpod.dart';

import '../../../core/errors/relay_failure.dart';
import '../data/chat_models.dart';
import '../data/chat_repository.dart';

/// A conversation as the Chats tab shows it (UIA-018, UID-019).
class ConversationItem {
  const ConversationItem({
    required this.id,
    required this.peerHandle,
    required this.lastActivityAt,
    this.lastMessagePreview,
    this.unreadCount = 0,
  });

  factory ConversationItem.fromData(ConversationSummary summary) {
    return ConversationItem(
      id: summary.id,
      peerHandle: summary.peerHandle,
      lastActivityAt: summary.lastActivityAt,
      lastMessagePreview: summary.lastMessagePreview,
      unreadCount: summary.unreadCount,
    );
  }

  final String id;
  final String peerHandle;
  final DateTime lastActivityAt;
  final String? lastMessagePreview;
  final int unreadCount;
}

/// Delivery state as the timeline shows it (UID-019, UID-020).
enum MessageState { pending, sent, delivered, read, failed }

/// One message as the timeline shows it.
class MessageItem {
  const MessageItem({
    required this.id,
    required this.clientMessageId,
    required this.senderIsMe,
    required this.sentAt,
    required this.state,
    this.text,
    this.parked = false,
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
    );
  }

  final String id;
  final String clientMessageId;
  final bool senderIsMe;
  final DateTime sentAt;
  final MessageState state;
  final String? text;
  final bool parked;
}

/// Conversations for the Chats tab, newest activity first.
final conversationsProvider =
    StreamProvider.autoDispose<List<ConversationItem>>((ref) {
      final repository = ref.watch(chatRepositoryProvider);
      return repository.watchConversations().map(
        (items) => items.map(ConversationItem.fromData).toList(),
      );
    });

/// Messages of one conversation, newest first (the list is reversed, UID-027).
final messagesProvider = StreamProvider.autoDispose
    .family<List<MessageItem>, String>((ref, conversationId) {
      final repository = ref.watch(chatRepositoryProvider);
      return repository
          .watchMessages(conversationId)
          .map((items) => items.map(MessageItem.fromData).toList());
    });

/// Connection state for the banner (UID-018).
class ConnectionStatus {
  const ConnectionStatus({
    this.connected = true,
    this.offlineFor = Duration.zero,
  });

  final bool connected;
  final Duration offlineFor;
}

/// Tracks how long the engine has been offline so the banner can wait two
/// seconds before appearing (UID-018).
final connectionStatusProvider =
    NotifierProvider.autoDispose<ConnectionStatusController, ConnectionStatus>(
      ConnectionStatusController.new,
    );

class ConnectionStatusController extends Notifier<ConnectionStatus> {
  Timer? _ticker;
  StreamSubscription<ConnectionPhase>? _subscription;

  @override
  ConnectionStatus build() {
    final repository = ref.watch(chatRepositoryProvider);
    try {
      _subscription = repository.watchConnection().listen(
        (phase) => _onConnected(phase == ConnectionPhase.live),
        onError: (Object _) {},
      );
    } on UnimplementedError {
      // The engine is not wired yet, so there is nothing to report.
      return const ConnectionStatus();
    }
    ref.onDispose(() {
      _subscription?.cancel();
      _ticker?.cancel();
    });
    return const ConnectionStatus();
  }

  void _onConnected(bool connected) {
    if (connected) {
      _ticker?.cancel();
      _ticker = null;
      state = const ConnectionStatus();
      return;
    }
    if (_ticker != null) return;
    _ticker = Timer.periodic(const Duration(seconds: 1), (_) {
      state = ConnectionStatus(
        connected: false,
        offlineFor: state.offlineFor + const Duration(seconds: 1),
      );
    });
  }
}

/// Repository actions a conversation screen may trigger (UIA-003).
final chatActionsProvider = Provider.autoDispose<ChatActions>((ref) {
  return ChatActions(ref.watch(chatRepositoryProvider));
});

class ChatActions {
  const ChatActions(this._repository);

  final ChatRepository _repository;

  /// Loads one older page when the timeline is scrolled near its top
  /// (UIA-029).
  Future<void> loadOlder(String conversationId) =>
      _repository.loadOlder(conversationId);
}

/// Composer state for one conversation (UID-035: screen-scoped, autoDispose).
class ComposerState {
  const ComposerState({this.draft = '', this.sending = false, this.failure});

  final String draft;
  final bool sending;
  final RelayFailure? failure;
}

final composerProvider = NotifierProvider.autoDispose
    .family<ComposerController, ComposerState, String>(ComposerController.new);

class ComposerController extends Notifier<ComposerState> {
  ComposerController(this._conversationId);

  final String _conversationId;

  @override
  ComposerState build() => const ComposerState();

  void setDraft(String draft) {
    state = ComposerState(draft: draft, sending: state.sending);
  }

  Future<void> send() async {
    final text = state.draft.trim();
    if (text.isEmpty || state.sending) return;
    state = ComposerState(draft: state.draft, sending: true);
    try {
      await ref.read(chatRepositoryProvider).send(_conversationId, text);
      state = const ComposerState();
    } on RelayFailure catch (failure) {
      state = ComposerState(draft: state.draft, failure: failure);
    } on Object {
      state = ComposerState(
        draft: state.draft,
        failure: const RelayFailure(RelayErrorCode.internal),
      );
    }
  }

  Future<void> retry(String clientMessageId) async {
    try {
      await ref
          .read(chatRepositoryProvider)
          .retry(_conversationId, clientMessageId);
    } on RelayFailure catch (failure) {
      state = ComposerState(draft: state.draft, failure: failure);
    }
  }
}

/// State of the new chat form.
class NewChatState {
  const NewChatState({
    this.busy = false,
    this.notFound = false,
    this.isSelf = false,
    this.failure,
  });

  final bool busy;
  final bool notFound;
  final bool isSelf;
  final RelayFailure? failure;
}

final newChatProvider =
    NotifierProvider.autoDispose<NewChatController, NewChatState>(
      NewChatController.new,
    );

class NewChatController extends Notifier<NewChatState> {
  @override
  NewChatState build() => const NewChatState();

  Future<ConversationItem?> open(String handle) async {
    state = const NewChatState(busy: true);
    final repository = ref.read(chatRepositoryProvider);
    try {
      if (await repository.isSelf(handle)) {
        state = const NewChatState(isSelf: true);
        return null;
      }
      final conversation = await repository.openDirect(handle);
      state = const NewChatState();
      return ConversationItem.fromData(conversation);
    } on RelayFailure catch (failure) {
      state = NewChatState(
        notFound: failure.code == RelayErrorCode.notFound,
        failure: failure,
      );
      return null;
    } on Object {
      state = const NewChatState(
        failure: RelayFailure(RelayErrorCode.internal),
      );
      return null;
    }
  }
}
