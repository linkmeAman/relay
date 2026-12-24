import 'dart:async';

import 'package:flutter_riverpod/flutter_riverpod.dart';

import '../data/chat_repository.dart';
import 'chat_providers.dart';
import 'timeline_builder.dart';

/// The stored summary of one conversation: its peer for the header, and the
/// read cursor the screen captures on open (`design/14` §3.1). Null when this
/// device doesn't hold it.
final conversationSummaryProvider = FutureProvider.autoDispose
    .family<ConversationItem?, String>((ref, conversationId) async {
      final repository = ref.watch(chatRepositoryProvider);
      final summary = await repository.conversation(conversationId);
      return summary == null ? null : ConversationItem.fromData(summary);
    });

/// What one open conversation tracks beyond its messages (`design/14` §3.2).
class ConversationViewState {
  const ConversationViewState({
    this.lastReadAtOpen,
    this.newWhileAway = 0,
    this.loadingOlder = false,
  });

  /// The summary's read cursor, captured once when the screen opened, before
  /// any `markRead`; null until the summary has loaded.
  final int? lastReadAtOpen;

  /// Peer messages that arrived while scrolled up, for the jump badge.
  final int newWhileAway;

  /// An older page is being fetched; the timeline shows a spinner on top.
  final bool loadingOlder;

  ConversationViewState copyWith({int? newWhileAway, bool? loadingOlder}) {
    return ConversationViewState(
      lastReadAtOpen: lastReadAtOpen,
      newWhileAway: newWhileAway ?? this.newWhileAway,
      loadingOlder: loadingOlder ?? this.loadingOlder,
    );
  }

  @override
  bool operator ==(Object other) =>
      other is ConversationViewState &&
      other.lastReadAtOpen == lastReadAtOpen &&
      other.newWhileAway == newWhileAway &&
      other.loadingOlder == loadingOlder;

  @override
  int get hashCode => Object.hash(lastReadAtOpen, newWhileAway, loadingOlder);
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
class ConversationController extends Notifier<ConversationViewState> {
  ConversationController(this._conversationId);

  static const Duration markReadDebounce = Duration(milliseconds: 300);

  final String _conversationId;

  Timer? _markRead;
  bool _atBottom = true;
  bool _resumed = true;
  bool _loaded = false;
  int? _captured;
  int _newestConfirmed = 0;
  int _visibleConfirmed = 0;
  int _lastMarked = 0;
  final Set<int> _marking = {};

  @override
  ConversationViewState build() {
    ref.onDispose(() => _markRead?.cancel());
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
    final items = messages.read().value;
    if (items != null) {
      _loaded = true;
      _newestConfirmed = _newestOf(items);
    }
    _schedule();
    return ConversationViewState(lastReadAtOpen: _captured);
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
  Future<void> loadOlder() async {
    if (state.loadingOlder) return;
    state = state.copyWith(loadingOlder: true);
    try {
      await ref.read(chatActionsProvider).loadOlder(_conversationId);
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
    );
    _schedule();
  }

  void _onMessages(AsyncValue<List<MessageItem>> next) {
    final items = next.value;
    if (items == null) return;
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
      _atBottom && _resumed && _captured != null && _newestConfirmed > _covered;

  bool get _canFlush =>
      _atBottom &&
      _resumed &&
      _captured != null &&
      _targetReadSequence > _covered;

  void _schedule() {
    if (!_canSchedule) return;
    _markRead?.cancel();
    _markRead = Timer(markReadDebounce, _flush);
  }

  void _flush() {
    if (!_canFlush) return;
    final upTo = _targetReadSequence;
    _marking.add(upTo);
    unawaited(
      ref
          .read(chatRepositoryProvider)
          .markRead(_conversationId, upTo)
          .then(
            (_) {
              _marking.remove(upTo);
              if (upTo > _lastMarked) _lastMarked = upTo;
            },
            onError: (Object _) {
              _marking.remove(upTo);
            },
          ),
    );
  }

  /// The read cursor of a loaded summary; 0 when the conversation isn't
  /// stored or failed to load, which shows no divider.
  static int? _captureOf(AsyncValue<ConversationItem?> summary) {
    if (summary.hasError) return 0;
    if (!summary.hasValue) return null;
    return summary.value?.lastReadSequence ?? 0;
  }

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
