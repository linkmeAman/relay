import 'dart:async';

import 'package:flutter_riverpod/flutter_riverpod.dart';

import '../data/chat_repository.dart';
import 'chat_providers.dart';
import 'timeline_builder.dart';

/// The stored summary of one conversation, followed while it is open: its peer
/// for the header, its start for the info page, and the read cursor the screen
/// captures on open (`design/14` §3.1). Null when this device doesn't hold it.
/// A storage failure shows at once, as in [conversationsProvider].
final conversationSummaryProvider = StreamProvider.autoDispose
    .family<ConversationItem?, String>((ref, conversationId) {
      final repository = ref.watch(chatRepositoryProvider);
      return repository
          .watchConversation(conversationId)
          .map((chat) => chat == null ? null : ConversationItem.fromData(chat));
    }, retry: retryUnlessStorage);

/// [summary] without what an earlier read left: after an account change that
/// would be a chat of the old account.
AsyncValue<ConversationItem?> _current(AsyncValue<ConversationItem?> summary) {
  if (summary.isLoading || summary.retrying) return const AsyncLoading();
  return switch (summary) {
    AsyncError(:final error, :final stackTrace) => AsyncError(
      error,
      stackTrace,
    ),
    _ => AsyncData(summary.value),
  };
}

/// Identity of a chat peer, including whether the account was deleted.
class ChatPeer {
  const ChatPeer(this.handle, this.deleted);

  final String handle;
  final bool deleted;

  @override
  bool operator ==(Object other) =>
      other is ChatPeer && other.handle == handle && other.deleted == deleted;

  @override
  int get hashCode => Object.hash(handle, deleted);
}

/// The username of the person in one chat, null when this device doesn't hold
/// the chat. Unlike the summary it never carries a name of an old account.
final chatPeerProvider = Provider.autoDispose
    .family<AsyncValue<ChatPeer?>, String>((ref, conversationId) {
      final summary = ref.watch(conversationSummaryProvider(conversationId));
      return _current(summary).whenData(
        (chat) =>
            chat == null ? null : ChatPeer(chat.peerHandle, chat.peerDeleted),
      );
    });

/// When the chat was created, null while this device doesn't know. Like the
/// name it never comes from an old account.
final chatStartProvider = Provider.autoDispose.family<DateTime?, String>((
  ref,
  conversationId,
) {
  final summary = ref.watch(conversationSummaryProvider(conversationId));
  return _current(summary).value?.startedAt;
});

/// The person in one chat and the contact state the server confirmed (ADR-063).
class ChatContact {
  const ChatContact({
    required this.userId,
    required this.handle,
    required this.blockedByMe,
    required this.canBlock,
  });

  final String userId;
  final String handle;
  final bool blockedByMe;
  final bool canBlock;

  /// Whether there is a control: Unblock always, Block only where the server
  /// allows it.
  bool get canChange => blockedByMe || canBlock;

  @override
  bool operator ==(Object other) =>
      other is ChatContact &&
      other.userId == userId &&
      other.handle == handle &&
      other.blockedByMe == blockedByMe &&
      other.canBlock == canBlock;

  @override
  int get hashCode => Object.hash(userId, handle, blockedByMe, canBlock);
}

/// Null while the chat loads, when this device doesn't hold it, and when the
/// server is too old to tell; then there are no controls. Like the name it
/// never comes from an old account.
final chatContactProvider = Provider.autoDispose.family<ChatContact?, String>((
  ref,
  conversationId,
) {
  final summary = ref.watch(conversationSummaryProvider(conversationId));
  final chat = _current(summary).value;
  final contact = chat?.contactState;
  if (chat == null || chat.peerDeleted || contact == null) return null;
  return ChatContact(
    userId: chat.peerUserId,
    handle: chat.peerHandle,
    blockedByMe: contact.blockedByMe,
    canBlock: contact.canBlock,
  );
});

/// Whether the server lets the caller report the person in one chat (ADR-072):
/// also somebody who is blocked or whose account is deleted. False while the
/// chat loads and when the server is too old to tell.
final chatCanReportProvider = Provider.autoDispose.family<bool, String>((
  ref,
  conversationId,
) {
  final summary = ref.watch(conversationSummaryProvider(conversationId));
  return _current(summary).value?.contactState?.canReport ?? false;
});

/// What one open conversation tracks beyond its messages (`design/14` §3.2).
class ConversationViewState {
  const ConversationViewState({
    this.lastReadAtOpen,
    this.newWhileAway = 0,
    this.loadingOlder = false,
    this.generation = 0,
  });

  /// The summary's read cursor, captured once when the screen opened, before
  /// any `markRead`; null until the summary has loaded.
  final int? lastReadAtOpen;

  /// Peer messages that arrived while scrolled up, for the jump badge.
  final int newWhileAway;

  /// An older page is being fetched; the timeline shows a spinner on top.
  final bool loadingOlder;

  /// Counts the restarts for another account; after one, a screen has to open
  /// the gate again.
  final int generation;

  ConversationViewState copyWith({int? newWhileAway, bool? loadingOlder}) {
    return ConversationViewState(
      lastReadAtOpen: lastReadAtOpen,
      newWhileAway: newWhileAway ?? this.newWhileAway,
      loadingOlder: loadingOlder ?? this.loadingOlder,
      generation: generation,
    );
  }

  @override
  bool operator ==(Object other) =>
      other is ConversationViewState &&
      other.lastReadAtOpen == lastReadAtOpen &&
      other.newWhileAway == newWhileAway &&
      other.loadingOlder == loadingOlder &&
      other.generation == generation;

  @override
  int get hashCode =>
      Object.hash(lastReadAtOpen, newWhileAway, loadingOlder, generation);
}

final conversationControllerProvider = NotifierProvider.autoDispose
    .family<ConversationController, ConversationViewState, String>(
      ConversationController.new,
    );

/// Owns `markRead` for an open conversation (ADR-032 §3, `design/14` §3.2):
/// while the newest message is in view and the app is resumed, it marks the
/// newest confirmed sequence read, debounced by [markReadDebounce], again when
/// new peer messages arrive at the bottom, and when the app resumes. Widgets
/// only report the scroll position and the lifecycle.
///
/// Two screens can show the same chat and share this controller. Reading is
/// behind a gate that belongs to the screen no other page lies over: it opens
/// the gate with what it shows, and closes it when a page comes over it.
class ConversationController extends Notifier<ConversationViewState> {
  ConversationController(this._conversationId);

  static const Duration markReadDebounce = Duration(milliseconds: 300);

  /// How often a failed `markRead` is sent again before the next event.
  static const int markReadRetries = 3;

  final String _conversationId;

  Timer? _markRead;
  bool _atBottom = true;
  bool _resumed = true;
  bool _loaded = false;
  int? _captured;
  int _newestConfirmed = 0;
  int _visibleConfirmed = 0;
  int _lastMarked = 0;
  Set<int> _marking = {};

  /// Marks that failed since the last event or success.
  int _failures = 0;

  /// Open until a screen takes the gate over: without one there is nothing to
  /// report, so nothing is read.
  bool _gateOpen = true;
  Object? _viewer;
  int _generation = -1;

  @override
  ConversationViewState build() {
    // Runs at once when the account changes (`app.dart`), so no mark of the old
    // account can start before the next build.
    ref.onDispose(() {
      _markRead?.cancel();
      _gateOpen = false;
      _viewer = null;
    });
    _generation += 1;
    _atBottom = true;
    _loaded = false;
    _captured = null;
    _newestConfirmed = 0;
    _visibleConfirmed = 0;
    _lastMarked = 0;
    _marking = {};
    _failures = 0;
    final summary = ref.listen(
      conversationSummaryProvider(_conversationId),
      (_, next) => _onSummary(next),
    );
    final messages = ref.listen(
      messagesProvider(_conversationId),
      (_, next) => _onMessages(next),
    );
    final opened = summary.read();
    _captured = _captureOf(opened);
    final loaded = messages.read();
    final items = _isStale(loaded) ? null : loaded.value;
    if (items != null) {
      _loaded = true;
      _newestConfirmed = _newestOf(items);
    }
    _schedule();
    return ConversationViewState(
      lastReadAtOpen: _captured,
      generation: _generation,
    );
  }

  /// [viewer] shows the chat with no other page over it: from here on its
  /// reports count, starting with where it is scrolled to and the highest
  /// confirmed sequence in its viewport.
  void openGate(
    Object viewer, {
    required bool atBottom,
    required int visibleConfirmed,
  }) {
    _viewer = viewer;
    _gateOpen = true;
    setAtBottom(atBottom);
    setVisibleConfirmed(visibleConfirmed);
  }

  /// A page lies over [viewer], or it has closed. No new mark starts and what
  /// it reported is forgotten; a mark the engine already has may finish.
  /// Ignored when another screen has the gate. It is called while Flutter
  /// builds, so it leaves [state] alone.
  void closeGate(Object viewer) {
    if (!identical(_viewer, viewer)) return;
    _viewer = null;
    _gateOpen = false;
    _visibleConfirmed = 0;
    _markRead?.cancel();
  }

  /// Whether the newest message is in view (scroll offset under 48 px).
  void setAtBottom(bool atBottom) {
    if (_atBottom == atBottom) return;
    _atBottom = atBottom;
    if (!atBottom) {
      _markRead?.cancel();
      return;
    }
    if (state.newWhileAway != 0) state = state.copyWith(newWhileAway: 0);
    _schedule();
  }

  /// Whether the app is in the foreground (`AppLifecycleState.resumed`).
  void setResumed(bool resumed) {
    if (_resumed == resumed) return;
    _resumed = resumed;
    if (resumed) {
      _schedule();
    } else {
      _markRead?.cancel();
    }
  }

  /// Reports the highest confirmed sequence currently visible in the
  /// viewport, preventing off-screen unread messages above queued bubbles from
  /// being marked read prematurely.
  void setVisibleConfirmed(int sequence) {
    if (_visibleConfirmed == sequence) return;
    _visibleConfirmed = sequence;
    if (!_canFlush) {
      _markRead?.cancel();
    } else if (_markRead?.isActive != true) {
      _schedule();
    }
  }

  /// Fetches one older page, once per in-flight request (UIA-029).
  Future<void> loadOlder({int? beforeSequence}) async {
    if (state.loadingOlder) return;
    state = state.copyWith(loadingOlder: true);
    try {
      await ref
          .read(chatActionsProvider)
          .loadOlder(_conversationId, beforeSequence: beforeSequence);
    } on Object {
      // The loaded history still renders; the next scroll asks again.
    } finally {
      if (ref.mounted) state = state.copyWith(loadingOlder: false);
    }
  }

  void _onSummary(AsyncValue<ConversationItem?> next) {
    if (_captured != null) return;
    final captured = _captureOf(next);
    if (captured == null) return;
    _captured = captured;
    state = ConversationViewState(
      lastReadAtOpen: captured,
      newWhileAway: state.newWhileAway,
      loadingOlder: state.loadingOlder,
      generation: state.generation,
    );
    _schedule();
  }

  void _onMessages(AsyncValue<List<MessageItem>> next) {
    final items = next.value;
    if (items == null || _isStale(next)) return;
    var arrived = 0;
    if (_loaded) {
      for (final item in items) {
        final sequence = item.sequence;
        if (!item.senderIsMe &&
            sequence != null &&
            sequence > _newestConfirmed) {
          arrived += 1;
        }
      }
    }
    _loaded = true;
    _newestConfirmed = _newestOf(items);
    if (arrived > 0 && !_atBottom) {
      state = state.copyWith(newWhileAway: state.newWhileAway + arrived);
    }
    _schedule();
  }

  int get _targetReadSequence => _visibleConfirmed < _newestConfirmed
      ? _visibleConfirmed
      : _newestConfirmed;

  int get _covered => _marking.fold(_lastMarked, (max, n) => n > max ? n : max);

  bool get _canSchedule =>
      _gateOpen &&
      _atBottom &&
      _resumed &&
      _captured != null &&
      _newestConfirmed > _covered;

  bool get _canFlush =>
      _gateOpen &&
      _atBottom &&
      _resumed &&
      _captured != null &&
      _targetReadSequence > _covered;

  /// Something happened that can make a mark due: starts the debounce, and a
  /// mark that fails gets its retries back.
  void _schedule() {
    _failures = 0;
    if (!_canSchedule) return;
    _startDebounce();
  }

  void _startDebounce() {
    _markRead?.cancel();
    _markRead = Timer(markReadDebounce, _flush);
  }

  void _flush() {
    if (!_canFlush) return;
    final upTo = _targetReadSequence;
    // Another account gets its own set, which a late answer must not touch.
    final marking = _marking..add(upTo);
    unawaited(
      ref
          .read(chatRepositoryProvider)
          .markRead(_conversationId, upTo)
          .then(
            (_) {
              marking.remove(upTo);
              if (!identical(marking, _marking)) return;
              _failures = 0;
              if (upTo > _lastMarked) _lastMarked = upTo;
            },
            onError: (Object _) {
              marking.remove(upTo);
              if (identical(marking, _marking)) _retry();
            },
          ),
    );
  }

  /// Sends a failed mark again while the same messages are still being read.
  ///
  /// The engine answers once the position is stored on this device and reports
  /// it to the server by itself, so a failure means that nothing was stored
  /// and nobody else will try. A failure that lasts ends after
  /// [markReadRetries]; the next event starts afresh.
  void _retry() {
    _failures += 1;
    if (_failures > markReadRetries || !_canFlush) return;
    if (_markRead?.isActive != true) _startDebounce();
  }

  /// The read cursor of a loaded summary; 0 when the conversation isn't
  /// stored or failed to load, which shows no divider.
  static int? _captureOf(AsyncValue<ConversationItem?> summary) {
    if (summary.hasError) return 0;
    if (!summary.hasValue || _isStale(summary)) return null;
    return summary.value?.lastReadSequence ?? 0;
  }

  /// Whether [value] is what the old account left: a provider keeps showing it
  /// while it reads the chat for the new one.
  static bool _isStale(AsyncValue<Object?> value) =>
      value.isReloading && value.hasValue;

  static int _newestOf(List<MessageItem> items) {
    var newest = 0;
    for (final item in items) {
      final sequence = item.sequence;
      if (sequence != null && sequence > newest) newest = sequence;
    }
    return newest;
  }
}

/// The built timeline of one conversation; it runs here, never in `build()`
/// (UID-029), with the read cursor captured at open (`design/14` §0).
final timelineProvider = Provider.autoDispose
    .family<AsyncValue<ConversationTimeline>, String>((ref, conversationId) {
      final lastReadAtOpen = ref.watch(
        conversationControllerProvider(conversationId)
            .select((state) => state.lastReadAtOpen),
      );
      final messages = ref.watch(messagesProvider(conversationId));
      return messages.whenData(
        (items) => buildTimeline(items, lastReadAtOpen: lastReadAtOpen ?? 0),
      );
    });
