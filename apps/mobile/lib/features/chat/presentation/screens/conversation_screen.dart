import 'dart:async';
import 'dart:math' as math;

import 'package:flutter/foundation.dart';
import 'package:flutter/rendering.dart'
    show ScrollDirection, SliverMultiBoxAdaptorParentData;
import 'package:flutter/services.dart';
import 'package:material_ui/material_ui.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';

import '../../../../app/router/page_stack_observer.dart';
import '../../../../app/router/routes.dart';
import '../../../../core/errors/relay_error_text.dart';
import '../../../../core/errors/relay_failure.dart';
import '../../../../core/l10n/app_localizations.dart';
import '../../../../core/ui/brand/relay_illustration.dart';
import '../../../../core/ui/components/relay_app_bar.dart';
import '../../../../core/ui/components/relay_badge.dart';
import '../../../../core/ui/components/relay_banner.dart';
import '../../../../core/ui/components/relay_dialog.dart';
import '../../../../core/ui/components/relay_empty_view.dart';
import '../../../../core/ui/components/relay_error_view.dart';
import '../../../../core/ui/components/relay_icon_button.dart';
import '../../../../core/ui/components/relay_loading_view.dart';
import '../../../../core/ui/components/relay_message_bubble.dart';
import '../../../../core/ui/components/relay_message_card.dart';
import '../../../../core/ui/components/relay_settings_row.dart';
import '../../../../core/ui/components/relay_sheet.dart';
import '../../../../core/ui/components/relay_snackbar.dart';
import '../../../../core/ui/components/relay_date_chip.dart';
import '../../../../core/ui/components/relay_unread_divider.dart';
import '../../../../core/ui/feedback/relay_haptics.dart';
import '../../../../core/ui/formatting/relay_timestamp_label.dart';
import '../../../../core/ui/motion/relay_enter.dart';
import '../../../../core/ui/motion/relay_motion.dart';
import '../../../../core/ui/tokens/relay_layout.dart';
import '../../../../core/ui/tokens/relay_size.dart';
import '../../../../core/ui/tokens/relay_spacing.dart';
import '../../application/chat_providers.dart';
import '../../application/conversation_controller.dart';
import '../../application/saved_messages_providers.dart';
import '../../application/timeline_builder.dart';
import '../chat_extras.dart';
import '../widgets/chat_connection_banner.dart';
import '../widgets/chat_header.dart';
import '../widgets/composer_area.dart';
import '../widgets/credentials_unsaved_banner.dart';
import '../widgets/peer_name.dart';
import '../widgets/saved_message_bubble.dart';

/// Scroll offset under which the newest message counts as in view, so the
/// chat is marked read (`design/14` §3.2).
const double _bottomSlop = 48;

/// Distance from the top of the history that asks for an older page.
const double _loadOlderExtent = 600;

/// Screens one layout may search for the reading place. Flutter allows a list
/// ten layouts a frame; the rest is for its own corrections.
const int _searchScreens = 6;

/// Lets the page move the list while it is laid out, before anything is
/// painted. Unlike a scroll this tells no listener.
class _ReadingScrollController extends ScrollController {
  _ReadingScrollController(this.correction);

  /// The offset the list should have, given its new extent; null when it is
  /// right.
  final double? Function(ScrollPosition position, double max) correction;

  @override
  ScrollPosition createScrollPosition(
    ScrollPhysics physics,
    ScrollContext context,
    ScrollPosition? oldPosition,
  ) => _ReadingScrollPosition(
    physics: physics,
    context: context,
    oldPosition: oldPosition,
    correction: correction,
  );
}

class _ReadingScrollPosition extends ScrollPositionWithSingleContext {
  _ReadingScrollPosition({
    required super.physics,
    required super.context,
    required super.oldPosition,
    required this.correction,
  });

  final double? Function(ScrollPosition position, double max) correction;

  @override
  bool applyContentDimensions(double minScrollExtent, double maxScrollExtent) {
    final target = correction(this, maxScrollExtent);
    if (target == null || target == pixels) {
      return super.applyContentDimensions(minScrollExtent, maxScrollExtent);
    }
    correctPixels(target);
    return false; // The list is laid out again in this frame.
  }
}

/// A one-to-one chat (`design/14` §3): the header with the peer's username,
/// the timeline with date chips and the unread divider, jump-to-latest and the
/// composer (UID-019, UID-020, UID-027, UIA-029).
class ConversationScreen extends ConsumerStatefulWidget {
  const ConversationScreen({
    super.key,
    required this.conversationId,
    this.messageId,
    this.credentialsUnsaved,
    this.pages,
  });

  final String conversationId;
  final String? messageId;
  final ValueListenable<bool>? credentialsUnsaved;

  /// Tells whether another page lies over this chat, which then reads nothing
  /// (`design/14` §3.2). Without it the chat counts as never covered.
  final PageStackObserver? pages;

  @override
  ConsumerState<ConversationScreen> createState() => _ConversationScreenState();
}

class _ConversationScreenState extends ConsumerState<ConversationScreen> {
  late final _scroll = _ReadingScrollController(_correctReadingPlace);
  final GlobalKey _listKey = GlobalKey();
  final Map<int, BuildContext> _confirmedBubbles = {};
  late final AppLifecycleListener _lifecycle;

  /// Pending bubbles newer than this were sent here and rise in.
  final DateTime _openedAt = DateTime.now();
  bool _showJump = false;
  bool _measureScheduled = false;
  ConversationTimeline? _openedTimeline;
  int? _targetSequence;
  bool _findingTarget = false;
  bool _targetScheduled = false;
  bool _highlightTarget = false;
  int _openGeneration = 0;
  int _searchGeneration = 0;
  Timer? _highlightTimer;
  StreamSubscription<void>? _savedChanges;

  /// Whether the reader has left the newest message. Only the reader changes
  /// it: a layout that moves the list (a correction, the keyboard) does not,
  /// unless the list then stands at its very end.
  bool _away = false;

  /// What is being read when rows are about to change: a message, where it ends
  /// in the list and the offset of the list. The next layout moves the list by
  /// as much as the message has moved ([_correctReadingPlace]).
  ({int sequence, double end, double offset})? _readingPlace;

  /// The page of this chat in the navigator.
  Route<dynamic>? _route;

  /// The controller whose gate this screen opened, while its reports count;
  /// null while it is covered, in the background or waiting for a check. It is
  /// kept because the gate closes while Flutter builds, when no provider may be
  /// read, and in [dispose].
  ConversationController? _reportsTo;

  /// The newest check. A cover, the background and an account change count it
  /// up too, which drops a check that still waits.
  int _check = 0;

  ConversationController get _controller =>
      ref.read(conversationControllerProvider(widget.conversationId).notifier);

  void _registerConfirmed(int sequence, BuildContext bubbleContext) {
    _confirmedBubbles[sequence] = bubbleContext;
    if (_findingTarget && sequence == _targetSequence) _scheduleTarget();
  }

  void _unregisterConfirmed(int sequence, BuildContext bubbleContext) {
    if (identical(_confirmedBubbles[sequence], bubbleContext)) {
      _confirmedBubbles.remove(sequence);
    }
  }

  bool get _isCovered => widget.pages?.isOnTop(_route) == false;

  void _onPagesChanged() {
    if (_isCovered) {
      _stopReporting();
    } else if (_reportsTo == null) {
      _checkAfterFrame();
    }
  }

  /// Closes the gate at once. It runs while Flutter builds, so it changes no
  /// provider state.
  void _stopReporting() {
    _check += 1;
    _reportsTo?.closeGate(this);
    _reportsTo = null;
  }

  /// Opens the gate after a frame, when the list shows what the user sees.
  void _checkAfterFrame() {
    final check = _check += 1;
    WidgetsBinding.instance
      ..addPostFrameCallback((_) {
        if (!mounted || check != _check || _isCovered || _findingTarget) return;
        final lifecycle = WidgetsBinding.instance.lifecycleState;
        final resumed =
            lifecycle == null || lifecycle == AppLifecycleState.resumed;
        final controller = _controller..setResumed(resumed);
        if (!resumed) return;
        controller.openGate(
          this,
          atBottom: !_away,
          visibleConfirmed: _highestVisible(),
        );
        _reportsTo = controller;
      })
      ..ensureVisualUpdate();
  }

  void _scheduleMeasure() {
    if (_measureScheduled || _reportsTo == null) return;
    _measureScheduled = true;
    WidgetsBinding.instance.addPostFrameCallback((_) {
      _measureScheduled = false;
      if (!mounted) return;
      _reportsTo?.setVisibleConfirmed(_highestVisible());
    });
  }

  /// Where the bubble of [sequence] ends, from the newest end of the list; null
  /// while it is not laid out. Read from the list's own layout data, because
  /// global positions are not allowed during layout.
  double? _endOf(int sequence) {
    final bubble = _confirmedBubbles[sequence];
    var row = bubble?.findRenderObject();
    while (row != null && row.parentData is! SliverMultiBoxAdaptorParentData) {
      row = row.parent;
    }
    final data = row?.parentData as SliverMultiBoxAdaptorParentData?;
    final offset = data?.layoutOffset;
    if (offset == null || data!.keptAlive) return null;
    return offset + (bubble!.widget as _ConfirmedSequenceObserver).bottomGap;
  }

  /// Called when the timeline has changed and its rows have not yet. A list
  /// that scrolls is left alone: the scroll decides where it goes.
  void _keepReadingPlace(ConversationTimeline? after) {
    if (_readingPlace != null || _findingTarget || !_away) return;
    if (!_scroll.hasClients || _scroll.position.isScrollingNotifier.value) {
      return;
    }
    final sequence = _highestVisible();
    final end = _endOf(sequence);
    if (end == null || !_holds(after, sequence)) return;
    _readingPlace = (
      sequence: sequence,
      end: end,
      offset: _scroll.position.pixels,
    );
  }

  static bool _holds(ConversationTimeline? timeline, int sequence) =>
      timeline?.entries.any(
        (entry) => entry is TimelineBubble && entry.item.sequence == sequence,
      ) ??
      false;

  /// Runs in the layout of the list, again after each offset it returns. A
  /// message pushed out of the part that is laid out is looked for one screen
  /// further up each time.
  double? _correctReadingPlace(ScrollPosition position, double max) {
    final place = _readingPlace;
    if (place == null) return null;
    final end = _endOf(place.sequence);
    if (end != null) {
      _readingPlace = null;
      return (place.offset + end - place.end).clamp(0.0, max);
    }
    // A history that was away for a moment comes back as a new list, at 0.
    if (position.pixels < math.min(place.offset, max)) {
      return math.min(place.offset, max);
    }
    final screen = position.viewportDimension;
    final searched = (position.pixels - place.offset) / screen;
    if (position.pixels < max && searched < _searchScreens - 0.5) {
      return math.min(position.pixels + screen, max);
    }
    if (position.pixels < max) {
      _searchInNextFrame();
      return null;
    }
    _readingPlace = null;
    return place.offset;
  }

  /// More can arrive at once than one layout can search. Then the search goes
  /// on, a screen per frame, until the user takes the list or the message is
  /// gone. [_onScroll] doesn't hear of it: it is not the reader who scrolls.
  void _searchInNextFrame() {
    WidgetsBinding.instance.addPostFrameCallback((_) {
      final place = _readingPlace;
      if (!mounted || place == null || !_scroll.hasClients) return;
      final timeline =
          _openedTimeline ??
          ref.read(timelineProvider(widget.conversationId)).value;
      final found = _holds(timeline, place.sequence);
      if (!found) _readingPlace = null;
      final position = _scroll.position;
      final next = found
          ? position.pixels + position.viewportDimension
          : place.offset;
      _scroll
        ..removeListener(_onScroll)
        ..jumpTo(math.min(next, position.maxScrollExtent))
        ..addListener(_onScroll);
    });
  }

  /// The user takes the list: the search for the reading place ends, which
  /// would pull it away. A finger that only rests starts no scroll yet, and a
  /// mouse wheel puts no finger down, so the list reports both. The jumps of
  /// the search itself have no direction.
  void _onUserTakesList() {
    _readingPlace = null;
    if (_findingTarget) {
      _searchGeneration++;
      if (_openedTimeline == null) {
        _savedChanges?.cancel();
        _savedChanges = null;
      }
      _findingTarget = false;
      _checkAfterFrame();
    }
  }

  bool _onUserScroll(UserScrollNotification notification) {
    if (notification.depth == 0 &&
        notification.direction != ScrollDirection.idle) {
      _onUserTakesList();
    }
    return false;
  }

  /// The highest confirmed sequence inside the list's viewport, or 0.
  int _highestVisible() {
    final listBox = _listKey.currentContext?.findRenderObject() as RenderBox?;
    if (listBox == null || !listBox.hasSize || !listBox.attached) return 0;
    final height = listBox.size.height;
    var maxVisible = 0;
    for (final entry in _confirmedBubbles.entries) {
      final ctx = entry.value;
      if (!ctx.mounted) continue;
      final box = ctx.findRenderObject() as RenderBox?;
      if (box == null || !box.hasSize || !box.attached) continue;
      final top = box.localToGlobal(Offset.zero, ancestor: listBox).dy;
      final bottom = top + box.size.height;
      if (bottom > 0 && top < height && entry.key > maxVisible) {
        maxVisible = entry.key;
      }
    }
    return maxVisible;
  }

  @override
  void initState() {
    super.initState();
    _scroll.addListener(_onScroll);
    _lifecycle = AppLifecycleListener(
      onStateChange: (state) {
        if (state == AppLifecycleState.resumed) {
          _checkAfterFrame();
        } else {
          _stopReporting();
          _controller.setResumed(false);
          // Ends a drag whose finger may never be reported as lifted.
          if (_scroll.hasClients) _scroll.jumpTo(_scroll.position.pixels);
        }
      },
    );
    widget.pages?.addListener(_onPagesChanged);
    if (widget.messageId != null) {
      _findingTarget = true;
      WidgetsBinding.instance.addPostFrameCallback((_) {
        if (mounted && _findingTarget) _openMessage();
      });
    }
    // After the first frame, when build keeps the controller alive.
    _checkAfterFrame();
  }

  @override
  void didUpdateWidget(ConversationScreen oldWidget) {
    super.didUpdateWidget(oldWidget);
    if (oldWidget.conversationId != widget.conversationId ||
        oldWidget.messageId != widget.messageId) {
      _clearOpenedMessage();
      if (widget.messageId != null) {
        _findingTarget = true;
        WidgetsBinding.instance.addPostFrameCallback((_) {
          if (mounted && _findingTarget) _openMessage();
        });
      }
    }
    if (oldWidget.pages != widget.pages) {
      oldWidget.pages?.removeListener(_onPagesChanged);
      widget.pages?.addListener(_onPagesChanged);
    } else if (oldWidget.conversationId == widget.conversationId) {
      return;
    }
    _stopReporting();
    _checkAfterFrame();
  }

  @override
  void dispose() {
    _clearOpenedMessage();
    widget.pages?.removeListener(_onPagesChanged);
    _stopReporting();
    _lifecycle.dispose();
    _scroll.removeListener(_onScroll);
    _scroll.dispose();
    super.dispose();
  }

  void _onScrollMetrics() {
    if (!_scroll.hasClients) return;
    final position = _scroll.position;
    if (position.pixels <= position.minScrollExtent) _away = false;
    _reportsTo?.setAtBottom(!_away);
    _scheduleMeasure();
    final showJump = position.pixels > position.viewportDimension;
    if (showJump != _showJump) setState(() => _showJump = showJump);
  }

  void _onScroll() {
    if (!_scroll.hasClients) return;
    _readingPlace = null;
    _away = _scroll.position.pixels >= _bottomSlop;
    _onScrollMetrics();
    // The list is reversed, so the top of the history is the end of its
    // extent (UIA-029).
    if (!_findingTarget && _scroll.position.extentAfter < _loadOlderExtent) {
      final entries = _openedTimeline?.entries;
      final oldest = entries?.whereType<TimelineBubble>().lastOrNull;
      _controller.loadOlder(beforeSequence: oldest?.item.sequence);
    }
  }

  /// Animates to the newest message, or jumps when it is more than three
  /// screens away or motion is reduced (`design/14` §3.2).
  void _jumpToLatest() {
    _readingPlace = null;
    if (!_scroll.hasClients) return;
    final position = _scroll.position;
    if (RelayMotion.reduced(context) ||
        position.pixels > position.viewportDimension * 3) {
      _scroll.jumpTo(0);
    } else {
      _scroll.animateTo(
        0,
        duration: RelayMotion.medium,
        curve: RelayMotion.standard,
      );
    }
  }

  void _onSent() {
    _readingPlace = null;
    if (_scroll.hasClients && _away) _scroll.jumpTo(0);
  }

  void _clearOpenedMessage() {
    _openGeneration++;
    _searchGeneration++;
    _savedChanges?.cancel();
    _savedChanges = null;
    _highlightTimer?.cancel();
    _openedTimeline = null;
    _targetSequence = null;
    _findingTarget = false;
    _highlightTarget = false;
  }

  Future<void> _openMessage({bool refresh = false}) async {
    final id = widget.messageId;
    if (id == null || !ref.read(savedMessagesAvailableProvider)) {
      _findingTarget = false;
      _checkAfterFrame();
      return;
    }
    final generation = ++_openGeneration;
    final searchGeneration = _searchGeneration;
    try {
      final loader = ref.read(savedMessageLoaderProvider);
      _savedChanges ??= loader.watchChanges().listen(
        (_) => _openMessage(refresh: true),
        onError: (Object _) {
          if (!mounted) return;
          _openGeneration++;
          setState(() {
            _openedTimeline = null;
            _findingTarget = false;
          });
          _checkAfterFrame();
          RelaySnackbar.show(
            context,
            message: AppLocalizations.of(context).savedMessagesActionError,
          );
        },
      );
      final window = await loader.messagesBackTo(widget.conversationId, id);
      if (!mounted ||
          generation != _openGeneration ||
          (_openedTimeline == null && searchGeneration != _searchGeneration)) {
        return;
      }
      final normal = ref.read(messagesProvider(widget.conversationId)).value;
      final byId = <String, MessageItem>{
        for (final message in window ?? <MessageItem>[]) message.id: message,
      };
      for (final item in normal ?? <MessageItem>[]) {
        if (byId[item.id]?.parked != true) byId[item.id] = item;
      }
      final target = byId[id];
      if (window == null || target == null || target.sequence == null) {
        if (refresh) setState(() => _openedTimeline = null);
        if (!refresh || _findingTarget) {
          _findingTarget = false;
          _checkAfterFrame();
          RelaySnackbar.show(
            context,
            message: AppLocalizations.of(context).savedMessageNotOnPhone,
          );
        }
        return;
      }
      final combined = byId.values.toList()
        ..sort((a, b) {
          if (a.sequence == null) return b.sequence == null ? 0 : -1;
          if (b.sequence == null) return 1;
          return b.sequence!.compareTo(a.sequence!);
        });
      final timeline = buildTimeline(
        combined,
        lastReadAtOpen:
            ref
                .read(conversationControllerProvider(widget.conversationId))
                .lastReadAtOpen ??
            0,
      );
      _keepReadingPlace(timeline);
      setState(() {
        _openedTimeline = timeline;
        _targetSequence = target.sequence;
      });
      if (target.parked && _findingTarget) {
        _findingTarget = false;
        _checkAfterFrame();
        RelaySnackbar.show(
          context,
          message: AppLocalizations.of(context).savedMessageNotOnPhone,
        );
      } else if (_findingTarget) {
        _scheduleTarget();
      }
    } on Object {
      if (!mounted ||
          generation != _openGeneration ||
          (_openedTimeline == null && searchGeneration != _searchGeneration)) {
        return;
      }
      if (refresh) setState(() => _openedTimeline = null);
      _findingTarget = false;
      _checkAfterFrame();
      RelaySnackbar.show(
        context,
        message: AppLocalizations.of(context).savedMessagesActionError,
      );
    }
  }

  void _scheduleTarget() {
    if (_targetScheduled) return;
    _targetScheduled = true;
    WidgetsBinding.instance.addPostFrameCallback((_) {
      _targetScheduled = false;
      if (!mounted || !_findingTarget || !_scroll.hasClients) return;
      final target = _confirmedBubbles[_targetSequence];
      if (target != null && target.mounted) {
        _findingTarget = false;
        Scrollable.ensureVisible(target, alignment: 0.5);
        _checkAfterFrame();
        setState(() => _highlightTarget = true);
        _highlightTimer?.cancel();
        _highlightTimer = Timer(const Duration(seconds: 2), () {
          if (mounted) setState(() => _highlightTarget = false);
        });
        return;
      }
      final position = _scroll.position;
      if (position.pixels >= position.maxScrollExtent) {
        _findingTarget = false;
        _checkAfterFrame();
        return;
      }
      _scroll.jumpTo(
        (position.pixels + position.viewportDimension).clamp(
          position.minScrollExtent,
          position.maxScrollExtent,
        ),
      );
      _scheduleTarget();
    });
    WidgetsBinding.instance.ensureVisualUpdate();
  }

  @override
  Widget build(BuildContext context) {
    if (widget.messageId != null && ref.watch(savedMessagesAvailableProvider)) {
      ref.watch(savedMessageLoaderProvider);
      ref.listen(savedMessageLoaderProvider, (previous, next) {
        if (previous != null && !identical(previous, next)) {
          _clearOpenedMessage();
        }
      });
    }
    // The controller owns markRead for as long as the chat is open. After an
    // account change it starts again, with its gate closed.
    ref.listen(
      conversationControllerProvider(widget.conversationId)
          .select((state) => state.generation),
      (_, _) {
        _clearOpenedMessage();
        _readingPlace = null;
        _away = _scroll.hasClients && _scroll.position.pixels >= _bottomSlop;
        _stopReporting();
        _checkAfterFrame();
      },
    );
    ref.listen(timelineProvider(widget.conversationId), (_, after) {
      if (_openedTimeline == null) _keepReadingPlace(after.value);
      _scheduleMeasure();
      if (_openedTimeline != null || _findingTarget) {
        _openMessage(refresh: true);
      }
    });
    ref.watch(chatExtrasProvider)?.watchChat(ref, widget.conversationId);
    final router = GoRouter.maybeOf(context);
    // Built here, so that a keyboard that moves lays them out but doesn't build
    // the messages again.
    final timeline = Expanded(
      child: Stack(
        children: [
          Positioned.fill(
            child: NotificationListener<ScrollMetricsNotification>(
              onNotification: (notification) {
                if (notification.depth == 0) _onScrollMetrics();
                return false;
              },
              child: NotificationListener<UserScrollNotification>(
                onNotification: _onUserScroll,
                child: Listener(
                  onPointerDown: (_) => _onUserTakesList(),
                  child: _Body(
                    conversationId: widget.conversationId,
                    scroll: _scroll,
                    listKey: _listKey,
                    openedAt: _openedAt,
                    openedTimeline: _openedTimeline,
                    highlightedSequence: _highlightTarget
                        ? _targetSequence
                        : null,
                    onRegisterConfirmed: _registerConfirmed,
                    onUnregisterConfirmed: _unregisterConfirmed,
                  ),
                ),
              ),
            ),
          ),
          if (_showJump)
            PositionedDirectional(
              end: RelaySpacing.lg,
              bottom: RelaySpacing.lg,
              child: _JumpToLatest(
                conversationId: widget.conversationId,
                onPressed: _jumpToLatest,
              ),
            ),
        ],
      ),
    );
    // A link can put another chat into this screen; the key gives each
    // chat its own field.
    final composer = ComposerArea(
      key: ValueKey(widget.conversationId),
      conversationId: widget.conversationId,
      onSent: _onSent,
    );
    final scaffold = Scaffold(
      appBar: RelayAppBar(
        leading: router == null
            ? null
            : IconButton(
                tooltip: MaterialLocalizations.of(context).backButtonTooltip,
                icon: const Icon(Icons.arrow_back_rounded),
                onPressed: () => _back(router),
              ),
        title: ChatHeader(conversationId: widget.conversationId),
        actions: [ChatOptionsButton(conversationId: widget.conversationId)],
      ),
      body: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          const SafeArea(bottom: false, child: ChatConnectionBanner()),
          SafeArea(
            top: false,
            bottom: false,
            child: CredentialsUnsavedBanner(unsaved: widget.credentialsUnsaved),
          ),
          _HistoryNotice(conversationId: widget.conversationId),
          Expanded(
            child: LayoutBuilder(
              builder: (context, constraints) => Column(
                crossAxisAlignment: CrossAxisAlignment.stretch,
                children: [
                  timeline,
                  // With large text over the keyboard, a long message and the
                  // line under it can need more than there is.
                  ConstrainedBox(
                    constraints: BoxConstraints(
                      maxHeight: constraints.maxHeight,
                    ),
                    child: composer,
                  ),
                ],
              ),
            ),
          ),
        ],
      ),
    );
    return _RouteReader(
      onRoute: (route) => _route = route,
      // Opened cold (a push deep link) there is nothing below this chat, so
      // back goes to Chats instead of leaving the app (`design/12` §4).
      child: router == null
          ? scaffold
          : PopScope(
              canPop: router.canPop(),
              onPopInvokedWithResult: (didPop, result) {
                if (!didPop) router.goNamed(AppRoutes.chatsName);
              },
              child: scaffold,
            ),
    );
  }

  void _back(GoRouter router) {
    if (router.canPop()) {
      router.pop();
    } else {
      router.goNamed(AppRoutes.chatsName);
    }
  }
}

/// Hands over the route it is in. It is a widget of its own because that lookup
/// builds the caller again whenever a page or a sheet opens or closes above,
/// and the chat has no need for that.
class _RouteReader extends StatelessWidget {
  const _RouteReader({required this.onRoute, required this.child});

  final ValueChanged<Route<dynamic>?> onRoute;
  final Widget child;

  @override
  Widget build(BuildContext context) {
    onRoute(ModalRoute.of(context));
    return child;
  }
}

class _Body extends ConsumerWidget {
  const _Body({
    required this.conversationId,
    required this.scroll,
    required this.listKey,
    required this.openedAt,
    required this.openedTimeline,
    required this.highlightedSequence,
    required this.onRegisterConfirmed,
    required this.onUnregisterConfirmed,
  });

  final String conversationId;
  final ScrollController scroll;
  final GlobalKey listKey;
  final DateTime openedAt;
  final ConversationTimeline? openedTimeline;
  final int? highlightedSequence;
  final void Function(int sequence, BuildContext context) onRegisterConfirmed;
  final void Function(int sequence, BuildContext context) onUnregisterConfirmed;

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final l10n = AppLocalizations.of(context);
    final shape = openedTimeline != null
        ? AsyncData(openedTimeline!.entries.length)
        : ref.watch(
            timelineProvider(conversationId).select(
              (state) => state.whenData((timeline) => timeline.entries.length),
            ),
          );
    return shape.when(
      loading: () => Center(
        child: RelayLoadingView(label: l10n.conversationLoading, compact: true),
      ),
      error: (error, _) {
        final failure = error is RelayFailure
            ? error
            : const RelayFailure(RelayErrorCode.internal);
        return Center(
          child: SingleChildScrollView(
            child: RelayErrorView(
              message: relayFailureText(l10n, failure),
              onRetry: relayFailureRetryable(failure)
                  ? () => ref.invalidate(messageWindowProvider(conversationId))
                  : null,
            ),
          ),
        );
      },
      data: (count) => count == 0
          ? _Empty(conversationId: conversationId)
          : _Timeline(
              conversationId: conversationId,
              count: count,
              scroll: scroll,
              listKey: listKey,
              openedAt: openedAt,
              openedTimeline: openedTimeline,
              highlightedSequence: highlightedSequence,
              onRegisterConfirmed: onRegisterConfirmed,
              onUnregisterConfirmed: onUnregisterConfirmed,
            ),
    );
  }
}

/// A failed history read, shown above the messages that did load: cached
/// and pending messages stay usable, and Retry reads again when the failure
/// is retryable (UID-017, UID-041, ADR-010).
class _HistoryNotice extends ConsumerWidget {
  const _HistoryNotice({required this.conversationId});

  final String conversationId;

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final failure = ref.watch(historyFailureProvider(conversationId));
    if (failure == null) return const SizedBox.shrink();
    final l10n = AppLocalizations.of(context);
    return SafeArea(
      top: false,
      bottom: false,
      child: Center(
        child: ConstrainedBox(
          constraints: const BoxConstraints(maxWidth: RelayLayout.listWidth),
          child: Padding(
            padding: const EdgeInsets.only(
              left: RelaySpacing.lg,
              top: RelaySpacing.sm,
              right: RelaySpacing.lg,
            ),
            child: RelayBanner(
              kind: RelayBannerKind.warning,
              message: l10n.conversationHistoryUnavailable,
              actionLabel: relayFailureRetryable(failure)
                  ? l10n.actionRetry
                  : null,
              onAction: relayFailureRetryable(failure)
                  ? () => ref.invalidate(messageWindowProvider(conversationId))
                  : null,
            ),
          ),
        ),
      ),
    );
  }
}

class _Empty extends ConsumerWidget {
  const _Empty({required this.conversationId});

  final String conversationId;

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final l10n = AppLocalizations.of(context);
    final peer = ref.watch(
      chatPeerProvider(conversationId).select((peer) => peer.value),
    );
    return Center(
      child: SingleChildScrollView(
        child: RelayEmptyView(
          illustration: RelayIllustrationKind.handoff,
          title: peer == null
              ? l10n.conversationFallbackTitle
              : peer.deleted
              ? peerName(l10n, peer.handle, deleted: true)
              : l10n.conversationEmptyTitle(peer.handle),
          message: peer?.deleted == true
              ? l10n.deletedCannotMessage
              : l10n.conversationEmptyBody,
        ),
      ),
    );
  }
}

class _Timeline extends ConsumerWidget {
  const _Timeline({
    required this.conversationId,
    required this.count,
    required this.scroll,
    required this.listKey,
    required this.openedAt,
    required this.openedTimeline,
    required this.highlightedSequence,
    required this.onRegisterConfirmed,
    required this.onUnregisterConfirmed,
  });

  final String conversationId;
  final int count;
  final ScrollController scroll;
  final GlobalKey listKey;
  final DateTime openedAt;
  final ConversationTimeline? openedTimeline;
  final int? highlightedSequence;
  final void Function(int sequence, BuildContext context) onRegisterConfirmed;
  final void Function(int sequence, BuildContext context) onUnregisterConfirmed;

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final loadingOlder = ref.watch(
      conversationControllerProvider(conversationId)
          .select((state) => state.loadingOlder),
    );
    // An opened window gets its older rows some frames after the load has
    // ended. Its loading row keeps its space, so that the list doesn't shrink
    // in between and move what the user reads.
    final hasLoadingRow = loadingOlder || openedTimeline != null;
    return ListView.builder(
      key: listKey,
      controller: scroll,
      reverse: true,
      padding: const EdgeInsets.symmetric(vertical: RelaySpacing.md),
      itemCount: count + (hasLoadingRow ? 1 : 0),
      itemBuilder: (context, index) {
        final Widget row = index == count
            ? Padding(
                padding: const EdgeInsets.all(RelaySpacing.md),
                child: Center(
                  child: SizedBox.square(
                    dimension: RelaySize.icon,
                    child: loadingOlder
                        ? const CircularProgressIndicator(strokeWidth: 2)
                        : null,
                  ),
                ),
              )
            : _TimelineRow(
                conversationId: conversationId,
                index: index,
                openedAt: openedAt,
                openedTimeline: openedTimeline,
                highlightedSequence: highlightedSequence,
                onRegisterConfirmed: onRegisterConfirmed,
                onUnregisterConfirmed: onUnregisterConfirmed,
              );
        return Center(
          child: ConstrainedBox(
            constraints: const BoxConstraints(maxWidth: RelayLayout.listWidth),
            child: row,
          ),
        );
      },
    );
  }
}

/// One timeline row, rebuilt only when its own entry changes (UID-030,
/// UIA-023).
class _TimelineRow extends ConsumerWidget {
  const _TimelineRow({
    required this.conversationId,
    required this.index,
    required this.openedAt,
    required this.openedTimeline,
    required this.highlightedSequence,
    required this.onRegisterConfirmed,
    required this.onUnregisterConfirmed,
  });

  final String conversationId;
  final int index;
  final DateTime openedAt;
  final ConversationTimeline? openedTimeline;
  final int? highlightedSequence;
  final void Function(int sequence, BuildContext context) onRegisterConfirmed;
  final void Function(int sequence, BuildContext context) onUnregisterConfirmed;

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final entry = openedTimeline != null
        ? openedTimeline!.entries.elementAtOrNull(index)
        : ref.watch(
            timelineProvider(conversationId)
                .select((state) => state.value?.entries.elementAtOrNull(index)),
          );
    final l10n = AppLocalizations.of(context);
    final locale = Localizations.localeOf(context);
    return switch (entry) {
      null => const SizedBox.shrink(),
      TimelineDateChip(:final day) => RelayDateChip(
        label: relayDayLabel(
          day,
          locale: locale,
          todayLabel: l10n.uiToday,
          yesterdayLabel: l10n.uiYesterday,
        ),
      ),
      TimelineUnreadDivider() => RelayUnreadDivider(
        label: l10n.conversationNewMessages,
      ),
      TimelineBubble(:final item, :final position) => Padding(
        // Around the observer, because this gap changes when the next message
        // joins the group: the reading place is the bubble without it.
        padding: EdgeInsets.only(
          left: RelaySpacing.lg,
          right: RelaySpacing.lg,
          bottom: RelayMessageBubble.spacingAfter(_relayPosition(position)),
        ),
        child: switch (item.sequence) {
          final seq? => _ConfirmedSequenceObserver(
            sequence: seq,
            bottomGap: RelayMessageBubble.spacingAfter(
              _relayPosition(position),
            ),
            onRegister: onRegisterConfirmed,
            onUnregister: onUnregisterConfirmed,
            child: highlightedSequence == seq
                ? TweenAnimationBuilder<double>(
                    key: const ValueKey('saved-message-highlight'),
                    tween: Tween(begin: 0, end: 1),
                    duration: RelayMotion.of(context, RelayMotion.medium),
                    builder: (context, value, child) => DecoratedBox(
                      decoration: BoxDecoration(
                        color: Theme.of(context).colorScheme.primaryContainer
                            .withValues(alpha: 0.45 * value),
                        borderRadius: BorderRadius.circular(12),
                      ),
                      child: child,
                    ),
                    child: _Bubble(
                      conversationId: conversationId,
                      item: item,
                      position: position,
                      openedAt: openedAt,
                    ),
                  )
                : _Bubble(
                    conversationId: conversationId,
                    item: item,
                    position: position,
                    openedAt: openedAt,
                  ),
          ),
          null => _Bubble(
            conversationId: conversationId,
            item: item,
            position: position,
            openedAt: openedAt,
          ),
        },
      ),
    };
  }
}

RelayBubblePosition _relayPosition(BubblePosition position) =>
    switch (position) {
      BubblePosition.single => RelayBubblePosition.single,
      BubblePosition.first => RelayBubblePosition.first,
      BubblePosition.middle => RelayBubblePosition.middle,
      BubblePosition.last => RelayBubblePosition.last,
    };

class _ConfirmedSequenceObserver extends StatefulWidget {
  const _ConfirmedSequenceObserver({
    required this.sequence,
    required this.bottomGap,
    required this.onRegister,
    required this.onUnregister,
    required this.child,
  });

  final int sequence;
  final double bottomGap;
  final void Function(int sequence, BuildContext context) onRegister;
  final void Function(int sequence, BuildContext context) onUnregister;
  final Widget child;

  @override
  State<_ConfirmedSequenceObserver> createState() =>
      _ConfirmedSequenceObserverState();
}

class _ConfirmedSequenceObserverState
    extends State<_ConfirmedSequenceObserver> {
  @override
  void initState() {
    super.initState();
    widget.onRegister(widget.sequence, context);
  }

  @override
  void didUpdateWidget(_ConfirmedSequenceObserver oldWidget) {
    super.didUpdateWidget(oldWidget);
    if (oldWidget.sequence != widget.sequence) {
      oldWidget.onUnregister(oldWidget.sequence, context);
      widget.onRegister(widget.sequence, context);
    }
  }

  @override
  void deactivate() {
    widget.onUnregister(widget.sequence, context);
    super.deactivate();
  }

  @override
  void activate() {
    super.activate();
    widget.onRegister(widget.sequence, context);
  }

  @override
  Widget build(BuildContext context) => widget.child;
}

class _Bubble extends ConsumerWidget {
  const _Bubble({
    required this.conversationId,
    required this.item,
    required this.position,
    required this.openedAt,
  });

  final String conversationId;
  final MessageItem item;
  final BubblePosition position;
  final DateTime openedAt;

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final l10n = AppLocalizations.of(context);
    final locale = Localizations.localeOf(context);
    final failed = item.state == MessageState.failed;
    final peer = ref.watch(
      chatPeerProvider(conversationId).select((peer) => peer.value),
    );
    final time = relayClockLabel(
      item.sentAt,
      locale: locale,
      use24HourFormat: MediaQuery.alwaysUse24HourFormatOf(context),
    );
    final status = switch (item.state) {
      MessageState.pending => RelayMessageStatus.pending,
      MessageState.sent => RelayMessageStatus.sent,
      MessageState.delivered => RelayMessageStatus.delivered,
      MessageState.read => RelayMessageStatus.read,
      MessageState.failed => RelayMessageStatus.failed,
    };
    final statusLabel = switch (item.state) {
      MessageState.pending => l10n.messageStatusPending,
      MessageState.sent => l10n.messageStatusSent,
      MessageState.delivered => l10n.messageStatusDelivered,
      MessageState.read => l10n.messageStatusRead,
      MessageState.failed => l10n.messageStatusFailed,
    };
    final senderLabel = item.senderIsMe
        ? l10n.messageSenderYou
        : (peer == null
              ? null
              : peerName(l10n, peer.handle, deleted: peer.deleted));
    final ownFailed = item.senderIsMe && failed;
    final extras = ref.watch(chatExtrasProvider);
    final card = item.card;
    final shownAsCard =
        extras != null && card != null && !item.parked && extras.shows(card);
    final canCopy =
        !item.parked &&
        item.text != null &&
        (!shownAsCard ||
            extras.canCopy(
              ref,
              conversationId: conversationId,
              card: card,
              senderIsMe: item.senderIsMe,
            ));
    final canRemind =
        extras != null &&
        extras.canRemind &&
        item.text != null &&
        card == null &&
        !ownFailed;
    final savedMessagesAvailable = ref.watch(savedMessagesAvailableProvider);
    final canSave =
        savedMessagesAvailable &&
        !item.parked &&
        item.text != null &&
        card == null &&
        item.sequence != null &&
        item.state != MessageState.pending &&
        item.state != MessageState.failed;
    final busy =
        canSave && ref.watch(savedMessageActionsProvider).contains(item.id);
    final hasOptions = canCopy || canRemind || ownFailed || canSave;
    void openOptions() => _showOptions(
      context,
      ref,
      canCopy: canCopy,
      canRemind: canRemind,
      canSave: canSave && !busy,
      failed: ownFailed,
    );

    final onRetry = ownFailed ? openOptions : null;
    final onLongPress = hasOptions
        ? () {
            RelayHaptics.selection();
            openOptions();
          }
        : null;

    return RelayEnter(
      key: ValueKey(item.clientMessageId),
      animate:
          item.senderIsMe &&
          item.state == MessageState.pending &&
          !item.sentAt.isBefore(openedAt),
      child: shownAsCard
          ? RelayMessageCard(
              outgoing: item.senderIsMe,
              time: time,
              status: status,
              statusLabel: statusLabel,
              failedLabel: l10n.messageFailedOptions,
              senderLabel: senderLabel,
              onRetry: onRetry,
              onLongPress: onLongPress,
              longPressHint: hasOptions ? l10n.messageOptionsTitle : null,
              child: extras.card(
                context,
                conversationId: conversationId,
                card: card,
                senderIsMe: item.senderIsMe,
              ),
            )
          : savedMessagesAvailable &&
                item.saved &&
                !item.parked &&
                item.text != null &&
                card == null &&
                item.sequence != null &&
                item.state != MessageState.pending &&
                !failed
          ? SavedMessageBubble(
              text: item.text,
              time: time,
              outgoing: item.senderIsMe,
              position: _relayPosition(position),
              status: status,
              statusLabel: statusLabel,
              savedLabel: l10n.savedMessageBookmark,
              senderLabel: senderLabel,
              onLongPress: onLongPress,
            )
          : RelayMessageBubble(
              text: item.text,
              time: time,
              outgoing: item.senderIsMe,
              parked: item.parked,
              position: _relayPosition(position),
              status: status,
              statusLabel: statusLabel,
              retryLabel: l10n.messageFailedOptions,
              removedLabel: l10n.uiMessageRemoved,
              senderLabel: senderLabel,
              onRetry: onRetry,
              onLongPress: onLongPress,
            ),
    );
  }

  /// Copy for any message whose text may be copied; Try again and Delete for
  /// your own failed sends (`design/14` §3.2, UID-020).
  void _showOptions(
    BuildContext context,
    WidgetRef ref, {
    required bool canCopy,
    required bool canRemind,
    required bool canSave,
    required bool failed,
  }) {
    if (!canCopy && !canRemind && !canSave && !failed) return;
    final l10n = AppLocalizations.of(context);
    final text = item.text;
    final extras = ref.read(chatExtrasProvider);
    RelaySheet.show<void>(
      context,
      title: l10n.messageOptionsTitle,
      child: Column(
        mainAxisSize: MainAxisSize.min,
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          if (canSave)
            RelaySettingsRow(
              title: item.saved ? l10n.savedMessagesRemove : l10n.actionSave,
              subtitle: item.saved ? null : l10n.savedMessageOnlyYou,
              icon: Icons.bookmark_rounded,
              onTap: () {
                Navigator.of(context).pop();
                _changeSaved(context, ref);
              },
            ),
          if (canCopy && text != null)
            RelaySettingsRow(
              title: l10n.actionCopyText,
              icon: Icons.content_copy_rounded,
              onTap: () async {
                Navigator.of(context).pop();
                await Clipboard.setData(ClipboardData(text: text));
                if (!context.mounted) return;
                RelaySnackbar.show(context, message: l10n.textCopied);
              },
            ),
          if (canRemind && extras != null && text != null)
            RelaySettingsRow(
              title: l10n.chatRemindMe,
              icon: Icons.notifications_none_rounded,
              onTap: () {
                Navigator.of(context).pop();
                extras.remindMe(context, conversationId, text);
              },
            ),
          if (failed) ...[
            RelaySettingsRow(
              title: l10n.actionTryAgain,
              icon: Icons.refresh_rounded,
              onTap: () {
                Navigator.of(context).pop();
                _retry(context, ref);
              },
            ),
            RelaySettingsRow(
              title: l10n.actionDeleteMessage,
              icon: Icons.delete_outline_rounded,
              destructive: true,
              onTap: () {
                Navigator.of(context).pop();
                _delete(context, ref);
              },
            ),
          ],
        ],
      ),
    );
  }

  Future<void> _changeSaved(BuildContext context, WidgetRef ref) async {
    final l10n = AppLocalizations.of(context);
    final actions = ref.read(savedMessageActionsProvider.notifier);
    try {
      if (item.saved) {
        await actions.unsave(item.id);
        return;
      }
      final result = await actions.save(conversationId, item.id);
      if (!context.mounted || result == null) return;
      switch (result) {
        case SaveMessageResult.saved:
          final router = GoRouter.maybeOf(context);
          RelaySnackbar.show(
            context,
            message: l10n.savedMessageSaved,
            actionLabel: router == null ? null : l10n.savedMessageOpen,
            onAction: router == null
                ? null
                : () => router.pushNamed(AppRoutes.savedMessagesName),
          );
        case SaveMessageResult.full:
          RelaySnackbar.show(context, message: l10n.savedMessagesFull);
        case SaveMessageResult.notAvailable:
          RelaySnackbar.show(context, message: l10n.savedMessageNotOnPhone);
      }
    } on Object {
      if (context.mounted) {
        RelaySnackbar.show(context, message: l10n.savedMessagesActionError);
      }
    }
  }

  Future<void> _retry(BuildContext context, WidgetRef ref) async {
    final l10n = AppLocalizations.of(context);
    final result = await ref
        .read(composerProvider(conversationId).notifier)
        .retry(item.clientMessageId);
    if (result is SendFailed && context.mounted) {
      RelaySnackbar.show(
        context,
        message: relayFailureText(l10n, result.failure),
      );
    }
  }

  Future<void> _delete(BuildContext context, WidgetRef ref) async {
    final l10n = AppLocalizations.of(context);
    final confirmed = await RelayDialog.confirm(
      context,
      title: l10n.deleteFailedTitle,
      body: l10n.deleteFailedBody,
      confirmLabel: l10n.actionDeleteMessage,
      cancelLabel: l10n.actionCancel,
      destructive: true,
    );
    if (!confirmed || !context.mounted) return;
    final result = await ref
        .read(composerProvider(conversationId).notifier)
        .discard(item.clientMessageId);
    if (result is SendFailed && context.mounted) {
      RelaySnackbar.show(
        context,
        message: relayFailureText(l10n, result.failure),
      );
    }
  }
}

/// The 48 dp jump button, with a badge counting peer messages that arrived
/// while scrolled up (`design/14` §3.2).
class _JumpToLatest extends ConsumerWidget {
  const _JumpToLatest({required this.conversationId, required this.onPressed});

  final String conversationId;
  final VoidCallback onPressed;

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final l10n = AppLocalizations.of(context);
    final count = ref.watch(
      conversationControllerProvider(conversationId)
          .select((state) => state.newWhileAway),
    );
    return Stack(
      clipBehavior: Clip.none,
      children: [
        RelayIconButton(
          icon: Icons.arrow_downward_rounded,
          tooltip: l10n.actionJumpToLatest,
          style: RelayIconButtonStyle.tonal,
          onPressed: onPressed,
        ),
        if (count > 0)
          PositionedDirectional(
            top: -RelaySpacing.xs,
            end: -RelaySpacing.xs,
            child: RelayBadge(
              count: count,
              semanticsLabel: l10n.jumpToLatestBadge(count),
            ),
          ),
      ],
    );
  }
}
