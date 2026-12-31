import 'dart:async';
import 'dart:convert';
import 'dart:math';

import 'package:relay/core/errors/relay_failure.dart';
import 'package:relay/features/chat/data/chat_models.dart';
import 'package:relay/features/chat/data/chat_repository.dart';
import 'package:relay/features/chat/data/draft_models.dart';
import 'package:relay/features/chat/domain/message_card.dart';

ConversationSummary conversation({
  String id = 'c-1',
  String peerHandle = 'alice',
  bool peerDeleted = false,
  String? preview = 'See you at 12',
  int unread = 0,
  DateTime? at,
  DateTime? startedAt,
  PreviewKind kind = PreviewKind.peer,
  PreviewState state = PreviewState.sent,
  int lastSequence = 0,
  int lastRead = 0,
  ContactState? contact,
  MessageCard? card,
}) {
  return ConversationSummary(
    id: id,
    peerUserId: 'u-$peerHandle',
    peerHandle: peerHandle,
    peerDeleted: peerDeleted,
    lastMessagePreview: preview,
    lastActivityAt: at ?? DateTime(2026, 12, 9, 9, 41),
    startedAt: startedAt,
    previewKind: kind,
    previewState: state,
    unreadCount: unread,
    lastSequence: lastSequence,
    lastReadSequence: lastRead,
    contactState: contact,
    lastMessageCard: card,
  );
}

ChatMessage message({
  String id = 'm-1',
  String? clientId,
  String conversationId = 'c-1',
  bool mine = true,
  String? text = 'See you at 12',
  ChatMessageStatus status = ChatMessageStatus.sent,
  DateTime? at,
  bool parked = false,
  bool saved = false,
  int? sequence,
  MessageCard? card,
}) {
  return ChatMessage(
    id: id,
    clientMessageId: clientId ?? '$id-client',
    conversationId: conversationId,
    senderIsMe: mine,
    text: text,
    sentAt: at ?? DateTime(2026, 12, 9, 9, 41),
    status: status,
    parked: parked,
    saved: saved,
    sequence: sequence,
    card: card,
  );
}

/// [conversation] under another name, for the fake whose own `conversation`
/// method hides it.
const _summary = conversation;

/// In-memory chat repository: streams emit their current value on listen and
/// again whenever a test changes it.
class FakeChatRepository implements ChatRepository {
  List<ConversationSummary> conversations = [_summary()];
  Map<String, List<ChatMessage>> messages = {
    'c-1': [message()],
  };
  Set<String> selfHandles = {'me'};

  /// Handles that belong to another account; anything else is not found.
  Set<String> knownHandles = {'alice', 'bob'};
  final List<String> lookups = [];

  /// When set, `lookup` waits for it, so a test can hold a lookup in flight.
  final Map<String, Completer<void>> lookupGates = {};
  String? myHandle = 'me';
  StorageOpenOutcome outcome = const StorageOpenOutcome.opened();
  int dismissRecoveryCalls = 0;
  final Map<String, RelayFailure> failures = {};
  ConnectionPhase phase = ConnectionPhase.live;
  bool unimplemented = false;

  /// What the engine announces: [_ofChats] when a chat changed, [_ofPending]
  /// when only a message on its way out did. The list hears both, a single chat
  /// only the first.
  final _conversations = StreamController<bool>.broadcast();
  static const _ofChats = true;
  static const _ofPending = false;
  final _messages = StreamController<String>.broadcast();
  final _connection = StreamController<void>.broadcast();
  final _myHandle = StreamController<void>.broadcast();
  Completer<void>? sendGate;
  Completer<void>? loadOlderGate;
  int loadOlderCalls = 0;
  int retryCalls = 0;
  final List<String> discarded = [];
  final List<({String conversationId, int upTo})> markedRead = [];
  final Map<int, Completer<void>> markReadGates = {};
  final List<String> sentTexts = [];

  /// How often the chat list was read.
  int listReads = 0;

  List<ConversationSummary> _list() {
    listReads += 1;
    return conversations.map(_row).toList();
  }

  static String _cut(String text) {
    final line = text.trim().split(RegExp(r'\s+')).join(' ');
    return line.runes.length > 80
        ? '${String.fromCharCodes(line.runes.take(80))}…'
        : line;
  }

  /// [chat] as the engine hands it out: with its draft, unless its newest
  /// message was not sent or it has unread ones (ADR-061). [conversations]
  /// never name a draft, [drafts] do.
  ConversationSummary _row(ConversationSummary chat) {
    final draft = drafts[chat.id];
    final hidden =
        chat.previewState == PreviewState.failed || chat.unreadCount > 0;
    return _with(chat, draft: draft == null || hidden ? null : _cut(draft));
  }

  static ConversationSummary _with(
    ConversationSummary chat, {
    int? unread,
    int? lastRead,
    String? draft,
  }) => ConversationSummary(
    id: chat.id,
    peerUserId: chat.peerUserId,
    peerHandle: chat.peerHandle,
    peerDeleted: chat.peerDeleted,
    lastActivityAt: chat.lastActivityAt,
    startedAt: chat.startedAt,
    lastMessagePreview: chat.lastMessagePreview,
    previewKind: chat.previewKind,
    previewState: chat.previewState,
    unreadCount: unread ?? chat.unreadCount,
    lastSequence: chat.lastSequence,
    lastReadSequence: lastRead ?? chat.lastReadSequence,
    draftPreview: draft,
    contactState: chat.contactState,
    lastMessageCard: chat.lastMessageCard,
  );

  static ConversationSummary _withNewest(
    ConversationSummary chat,
    ChatMessage? newest,
  ) => ConversationSummary(
    id: chat.id,
    peerUserId: chat.peerUserId,
    peerHandle: chat.peerHandle,
    peerDeleted: chat.peerDeleted,
    lastActivityAt: chat.lastActivityAt,
    startedAt: chat.startedAt,
    lastMessagePreview: switch (newest) {
      ChatMessage(parked: false, :final text?) => _cut(text),
      _ => null,
    },
    previewKind: switch (newest) {
      null => PreviewKind.none,
      ChatMessage(parked: true) => PreviewKind.parked,
      ChatMessage(senderIsMe: true) => PreviewKind.self,
      _ => PreviewKind.peer,
    },
    previewState: switch (newest?.status) {
      null => PreviewState.none,
      ChatMessageStatus.pending => PreviewState.pending,
      ChatMessageStatus.failed => PreviewState.failed,
      _ => PreviewState.sent,
    },
    unreadCount: chat.unreadCount,
    lastSequence: chat.lastSequence,
    lastReadSequence: chat.lastReadSequence,
    contactState: chat.contactState,
  );

  void _change(
    String conversationId,
    ConversationSummary Function(ConversationSummary chat) change,
  ) => conversations = [
    for (final chat in conversations)
      chat.id == conversationId ? change(chat) : chat,
  ];

  /// An own message was stored, sent or deleted: the row takes the newest one,
  /// first of all one that is not sent yet, and the list hears of it.
  void _ownMessagesChanged(String conversationId) {
    final list = messages[conversationId] ?? const [];
    final newest =
        list
            .where(
              (item) =>
                  item.status == ChatMessageStatus.pending ||
                  item.status == ChatMessageStatus.failed,
            )
            .firstOrNull ??
        list.firstOrNull;
    _change(conversationId, (chat) => _withNewest(chat, newest));
    _conversations.add(_ofPending);
  }

  @override
  Stream<List<ConversationSummary>> watchConversations() async* {
    _throwIfUnimplemented();
    yield _list();
    yield* _conversations.stream.map((_) => _list());
  }

  /// A history failure per conversation, reported next to its messages.
  final Map<String, RelayFailure> historyFailures = {};

  MessageWindow _window(String conversationId) => MessageWindow(
    messages[conversationId] ?? const [],
    historyFailure: historyFailures[conversationId],
  );

  /// How often a timeline subscribed; a retry subscribes again.
  int watchMessagesCalls = 0;

  @override
  Stream<MessageWindow> watchMessages(String conversationId) async* {
    watchMessagesCalls += 1;
    yield _window(conversationId);
    yield* _messages.stream.where((id) => id == conversationId).map(_window);
  }

  @override
  Stream<ConnectionPhase> watchConnection() async* {
    yield phase;
    yield* _connection.stream.map((_) => phase);
  }

  @override
  Future<bool> isSelf(String handle) async => selfHandles.contains(handle);

  @override
  Future<UserLookupResult> lookup(String handle) async {
    lookups.add(handle);
    final gate = lookupGates[handle];
    if (gate != null) await gate.future;
    final failure = failures['lookup'];
    if (failure != null) throw failure;
    if (selfHandles.contains(handle)) return const UserIsSelf();
    if (knownHandles.contains(handle)) return UserFound(handle);
    return const UserNotFound();
  }

  @override
  Stream<String?> watchMyHandle() async* {
    yield myHandle;
    yield* _myHandle.stream.map((_) => myHandle);
  }

  @override
  Future<StorageOpenOutcome> openOutcome() async {
    _throwIfUnimplemented();
    return outcome;
  }

  bool resetAvailable = false;
  int resetCalls = 0;
  int resetEligibilityCalls = 0;
  Completer<void>? resetGate;
  RelayFailure? resetFailure;

  @override
  Future<bool> canResetLocalData() async {
    resetEligibilityCalls += 1;
    return resetAvailable;
  }

  @override
  Future<void> resetLocalData() async {
    resetCalls += 1;
    await resetGate?.future;
    if (resetFailure case final failure?) throw failure;
  }

  @override
  void dismissRecoveryNotice() {
    dismissRecoveryCalls += 1;
    outcome = const StorageOpenOutcome.opened();
  }

  void setMyHandle(String? value) {
    myHandle = value;
    _myHandle.add(null);
  }

  @override
  Future<ConversationSummary> openDirect(String handle) async {
    final failure = failures['open'];
    if (failure != null) throw failure;
    return _summary(peerHandle: handle);
  }

  @override
  Future<ConversationSummary?> conversation(String conversationId) async {
    for (final summary in conversations) {
      if (summary.id == conversationId) return _row(summary);
    }
    return null;
  }

  @override
  Stream<ConversationSummary?> watchConversation(String conversationId) async* {
    yield await conversation(conversationId);
    yield* _conversations.stream
        .where((change) => change == _ofChats)
        .asyncMap((_) => conversation(conversationId));
  }

  /// Replaces the stored conversations, as an engine change would.
  void setConversations(List<ConversationSummary> value) {
    conversations = value;
    _conversations.add(_ofChats);
  }

  @override
  Future<void> markRead(String conversationId, int upToSequence) async {
    markedRead.add((conversationId: conversationId, upTo: upToSequence));
    final gate = markReadGates[upToSequence];
    if (gate != null) await gate.future;
    final chat = conversations
        .where((chat) => chat.id == conversationId)
        .firstOrNull;
    if (chat == null) return;
    final position = min(upToSequence, chat.lastSequence);
    if (position <= chat.lastReadSequence) return;
    final unread = (messages[conversationId] ?? const <ChatMessage>[])
        .where((item) => !item.senderIsMe && (item.sequence ?? 0) > position)
        .length;
    _change(
      conversationId,
      (chat) => _with(chat, unread: unread, lastRead: position),
    );
    _conversations.add(_ofChats);
  }

  @override
  Future<void> loadOlder(String conversationId, {int? beforeSequence}) async {
    loadOlderCalls += 1;
    final gate = loadOlderGate;
    if (gate != null) await gate.future;
  }

  @override
  Future<void> send(String conversationId, String text) async {
    sentTexts.add(text);
    final failure = failures['send'];
    final list = messages[conversationId] ?? [];
    final pending = message(
      id: 'pending-$text',
      text: text,
      status: ChatMessageStatus.pending,
      // The engine stamps a pending send with the device clock.
      at: DateTime.now(),
    );
    messages[conversationId] = [pending, ...list];
    _messages.add(conversationId);
    if (sendGate != null) await sendGate!.future;
    if (failure != null) {
      messages[conversationId] = [
        pending.copyWith(status: ChatMessageStatus.failed),
        ...list,
      ];
      _messages.add(conversationId);
      throw failure;
    }
    messages[conversationId] = [
      pending.copyWith(status: ChatMessageStatus.sent),
      ...list,
    ];
    _messages.add(conversationId);
  }

  /// The stored unsent text per conversation. The draft calls below follow the
  /// engine's rules (ADR-061), so that breaking one shows in a test.
  final Map<String, String> drafts = {};
  final Map<String, BigInt> _draftOwners = {};
  int _draftTickets = 0;

  /// The id of the stored draft and of the next save.
  final Map<String, String> _draftIds = {};
  final Map<String, int> _draftIdCounts = {};

  /// The owner whose last send has no answer. A new owner knows nothing of it.
  final Map<String, BigInt> _unanswered = {};

  /// Every draft call in order: `open`, `save <text>`, `leave <text>` or
  /// `send <id> <text>`.
  final List<String> draftCalls = [];

  /// The next answers, for a save and a send that store nothing. What an answer
  /// means for the commands after it holds: a refusal stays for that owner, a
  /// send without an answer refuses saves until its repeat, a sent text has used
  /// up its id, and a named id is the next one.
  final List<DraftSaveResult> saveAnswers = [];
  final List<DraftSendResult> sendAnswers = [];

  /// When set, every draft call waits for it.
  Completer<void>? draftGate;

  int _endedTickets = 0;

  /// The session ends: the engine removes its unsent text before it reports the
  /// sign-out, and refuses its owners from then on.
  void endSession() {
    drafts.clear();
    _endedTickets = _draftTickets;
  }

  bool _ended(BigInt ticket) => ticket <= BigInt.from(_endedTickets);

  String _newDraftId(String conversationId) {
    final count = (_draftIdCounts[conversationId] ?? 0) + 1;
    _draftIdCounts[conversationId] = count;
    return _draftIds[conversationId] = '$conversationId-send-$count';
  }

  /// What prepared answers called sent. No screen shows it.
  final List<ChatMessage> _sentUnseen = [];

  /// The own message that was stored under [sendId], in whatever chat.
  ChatMessage? _sentAs(String sendId) => messages.values
      .expand((list) => list)
      .followedBy(_sentUnseen)
      .where((item) => item.senderIsMe && item.clientMessageId == sendId)
      .firstOrNull;

  /// A chat without its owner, or with a newer one.
  void _loseOwner(String conversationId) => _draftOwners.remove(conversationId);
  void _replaceOwner(String conversationId) =>
      _draftOwners[conversationId] = BigInt.from(++_draftTickets);

  @override
  Future<OpenedDraft> openDraft(String conversationId) async {
    draftCalls.add('open');
    await draftGate?.future;
    if (failures['openDraft'] case final failure?) throw failure;
    final text = drafts[conversationId];
    final id = _draftIds[conversationId];
    return OpenedDraft(
      ticket: _draftOwners[conversationId] = BigInt.from(++_draftTickets),
      text: text ?? '',
      // Only a stored text keeps its id, and only if that is still unused.
      sendId: text != null && id != null && _sentAs(id) == null
          ? id
          : _newDraftId(conversationId),
    );
  }

  @override
  Future<DraftSaveResult> saveDraft(
    String conversationId, {
    required BigInt ticket,
    required String text,
    bool leaving = false,
  }) async {
    draftCalls.add('${leaving ? 'leave' : 'save'} $text');
    await draftGate?.future;
    DraftSaveResult? result;
    try {
      return result = _save(conversationId, ticket, text);
    } finally {
      // Only a refusal tells the list nothing: this box is not the one that
      // was left.
      if (leaving &&
          result != DraftSaveResult.notOpen &&
          result != DraftSaveResult.replaced &&
          result != DraftSaveResult.sessionEnded) {
        _conversations.add(_ofChats);
      }
    }
  }

  DraftSaveResult _save(String conversationId, BigInt ticket, String text) {
    if (failures['saveDraft'] case final failure?) throw failure;
    if (saveAnswers.isNotEmpty) {
      final answer = saveAnswers.removeAt(0);
      switch (answer) {
        case DraftSaveResult.notOpen:
          _loseOwner(conversationId);
        case DraftSaveResult.replaced:
          _replaceOwner(conversationId);
        case DraftSaveResult.sessionEnded:
          endSession();
        case DraftSaveResult.sendUnanswered:
          _unanswered[conversationId] = ticket;
        case DraftSaveResult.saved || DraftSaveResult.tooLong:
      }
      return answer;
    }
    if (_ended(ticket)) return DraftSaveResult.sessionEnded;
    final owner = _draftOwners[conversationId];
    if (owner == null) return DraftSaveResult.notOpen;
    if (owner != ticket) return DraftSaveResult.replaced;
    if (_unanswered[conversationId] == ticket) {
      return DraftSaveResult.sendUnanswered;
    }
    if (text.trim().isEmpty) {
      drafts.remove(conversationId);
      return DraftSaveResult.saved;
    }
    if (utf8.encode(text).length > 64 * 1024) return DraftSaveResult.tooLong;
    drafts[conversationId] = text;
    return DraftSaveResult.saved;
  }

  @override
  Future<DraftSendResult> sendDraft(
    String conversationId, {
    required BigInt ticket,
    required String sendId,
    required String text,
  }) async {
    draftCalls.add('send $sendId $text');
    await draftGate?.future;
    if (sendAnswers.isNotEmpty) {
      final answer = sendAnswers.removeAt(0);
      switch (answer) {
        case DraftSendUnknown():
          _unanswered[conversationId] = ticket;
        case DraftSent(nextSendId: final id, :final draftKept):
          _unanswered.remove(conversationId);
          _draftIds[conversationId] = id;
          _sentUnseen.add(
            message(
              clientId: sendId,
              conversationId: conversationId,
              text: text.trim(),
            ),
          );
          if (!draftKept) drafts.remove(conversationId);
          _conversations.add(_ofPending);
        case DraftNotSent(sendId: final id):
          _unanswered.remove(conversationId);
          _draftIds[conversationId] = id;
        case DraftSendNotOpen():
          _loseOwner(conversationId);
        case DraftSendReplaced():
          _replaceOwner(conversationId);
        case DraftSendSessionEnded():
          endSession();
        case DraftSendNoAnswer() || DraftSendNotReached() || DraftNotAccepted():
      }
      return answer;
    }
    final body = text.trim();
    if (body.isEmpty || utf8.encode(body).length > 8 * 1024) {
      return const DraftNotAccepted();
    }
    if (_ended(ticket)) return const DraftSendSessionEnded();
    final owner = _draftOwners[conversationId];
    if (owner == null) return const DraftSendNotOpen();
    if (owner != ticket) return const DraftSendReplaced();
    _unanswered.remove(conversationId);

    final stored = _sentAs(sendId);
    final sameMessage =
        stored == null ||
        (stored.conversationId == conversationId &&
            !stored.parked &&
            stored.text == body);
    if (stored == null) {
      sentTexts.add(body);
      final pending = message(
        id: sendId,
        clientId: sendId,
        conversationId: conversationId,
        text: body,
        status: ChatMessageStatus.pending,
        // The engine stamps a pending send with the device clock.
        at: DateTime.now(),
      );
      setMessages(conversationId, [pending, ...?messages[conversationId]]);
      await sendGate?.future;
      if (_ended(ticket)) return const DraftSendSessionEnded();
      final failed = failures.containsKey('send');
      setMessages(conversationId, [
        if (!failed) pending.copyWith(status: ChatMessageStatus.sent),
        // A test may have changed the list meanwhile.
        ...?messages[conversationId]?.where((item) => item.id != sendId),
      ]);
      if (failed) return DraftNotSent(sendId: sendId);
    }
    // A text saved under another id is not the one that was sent, so it stays.
    var next = _draftIds[conversationId]!;
    if (next == sendId) {
      if (sameMessage) drafts.remove(conversationId);
      next = _newDraftId(conversationId);
    }
    if (sameMessage) _ownMessagesChanged(conversationId);
    return sameMessage
        ? DraftSent(
            nextSendId: next,
            draftKept: drafts.containsKey(conversationId),
          )
        : DraftNotSent(sendId: next);
  }

  @override
  Future<void> retry(String conversationId, String clientMessageId) async {
    retryCalls += 1;
    messages[conversationId] = (messages[conversationId] ?? [])
        .map(
          (item) => item.clientMessageId == clientMessageId
              ? item.copyWith(status: ChatMessageStatus.sent)
              : item,
        )
        .toList();
    _messages.add(conversationId);
    _ownMessagesChanged(conversationId);
  }

  @override
  Future<void> discard(String conversationId, String clientMessageId) async {
    final list = messages[conversationId] ?? [];
    final index = list.indexWhere(
      (item) =>
          item.clientMessageId == clientMessageId &&
          item.status == ChatMessageStatus.failed,
    );
    if (index < 0) throw const RelayFailure(RelayErrorCode.invalidInput);
    discarded.add(clientMessageId);
    messages[conversationId] = [...list]..removeAt(index);
    _messages.add(conversationId);
    _ownMessagesChanged(conversationId);
  }

  /// Replaces a conversation's messages, as an engine change would.
  void setMessages(String conversationId, List<ChatMessage> value) {
    messages[conversationId] = value;
    _messages.add(conversationId);
  }

  void setPhase(ConnectionPhase value) {
    phase = value;
    _connection.add(null);
  }

  /// How often the user asked to reconnect after `replaced` (ADR-040).
  int reconnectCalls = 0;

  @override
  Future<void> reconnect() async {
    reconnectCalls += 1;
  }

  void _throwIfUnimplemented() {
    if (unimplemented) {
      throw UnimplementedError('the chat engine is not connected yet');
    }
  }
}
