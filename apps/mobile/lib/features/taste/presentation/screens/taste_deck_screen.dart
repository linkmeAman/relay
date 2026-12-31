import 'dart:math' as math;

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';

import '../../../../core/l10n/app_localizations.dart';
import '../../../../core/ui/brand/relay_illustration.dart';
import '../../../../core/ui/components/relay_button.dart';
import '../../../../core/ui/components/relay_empty_view.dart';
import '../../../../core/ui/components/relay_icon_button.dart';
import '../../../../core/ui/components/relay_scaffold.dart';
import '../../../../core/ui/navigation/push_once.dart';
import '../../../../core/ui/tokens/relay_layout.dart';
import '../../../../core/ui/tokens/relay_size.dart';
import '../../../../core/ui/tokens/relay_spacing.dart';
import '../../application/introduction_controller.dart';
import '../../application/taste_deck.dart';
import '../../application/taste_deck_controller.dart';
import '../../application/taste_pictures.dart';
import '../../domain/taste_models.dart';
import '../taste_routes.dart';
import '../widgets/answer_buttons.dart';
import '../widgets/answer_progress.dart';
import '../widgets/deck_feedback.dart';
import '../widgets/deck_news.dart';
import '../widgets/deck_notes.dart';
import '../widgets/equal_buttons.dart';
import '../widgets/hub_state.dart';
import '../widgets/swipe_deck.dart';
import '../widgets/taste_actions.dart';
import '../widgets/taste_gate.dart';

/// The deck: one card at a time, answered by drag, button or screen reader.
class TasteDeckScreen extends ConsumerWidget {
  const TasteDeckScreen({super.key, this.topBanner});

  final Widget? topBanner;

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final l10n = AppLocalizations.of(context);
    return TasteGate<TasteMember>(
      title: l10n.tasteDeckOpen,
      topBanner: topBanner,
      builder: (context, member, _) {
        final provider = tasteDeckProvider(member.membership.deckKey);
        Widget message(Widget child) => TasteMessagePage(
          title: l10n.tasteDeckOpen,
          topBanner: topBanner,
          child: child,
        );
        return switch (ref.watch(provider)) {
          TasteDeckLoading() => message(const TasteLoadingView()),
          TasteDeckFailed(:final failure) => message(
            TasteErrorView(
              failure,
              onRetry: () => ref.read(provider.notifier).reload(),
            ),
          ),
          TasteDeck(cards: []) => message(
            RelayEmptyView(
              illustration: RelayIllustrationKind.noResult,
              title: l10n.tasteNoCards,
            ),
          ),
          final TasteDeck deck => _DeckPage(
            key: ValueKey(member.membership.deckKey),
            deck: deck,
            deckKey: member.membership.deckKey,
            membership: member.membership,
            topBanner: topBanner,
          ),
        };
      },
    );
  }
}

class _DeckPage extends ConsumerStatefulWidget {
  const _DeckPage({
    super.key,
    required this.deck,
    required this.deckKey,
    required this.membership,
    required this.topBanner,
  });

  final TasteDeck deck;
  final TasteDeckKey deckKey;
  final TasteMembership membership;
  final Widget? topBanner;

  @override
  ConsumerState<_DeckPage> createState() => _DeckPageState();
}

class _DeckPageState extends ConsumerState<_DeckPage> {
  /// How many pictures load ahead of the one on top.
  static const int _ahead = 3;

  /// The comfortable card height before Undo and Skip move to the app bar.
  static const double _cardHeight = 160;

  /// The smallest height the card keeps when squeezed, so both answer buttons
  /// stay visible together.
  static const double _minCardHeight =
      RelaySize.illustrationCompact + RelaySpacing.md;

  /// The same for a phone on its side, where the page is a single column.
  static const double _sidewaysHeight = 480;

  final GlobalKey<SwipeDeckState> _cards = GlobalKey();
  final ScrollController _scroll = ScrollController();
  final Set<int> _pointers = {};
  final ValueNotifier<bool> _fingerDown = ValueNotifier(false);
  final ValueNotifier<bool> _flying = ValueNotifier(false);
  final ValueNotifier<bool> _hold = ValueNotifier(false);

  /// How often this visit reached the answers that an introduction needs. The
  /// after-20 page shows only once per visit and is read out once.
  int _reached = 0;

  /// Whether the after-20 page is currently shown in place of the cards.
  bool _after20 = false;

  /// Whether the page is lower than it needs. Only the page knows its height,
  /// so the app bar follows one frame later.
  bool _low = false;
  bool _disposed = false;

  @override
  void dispose() {
    _disposed = true;
    _scroll.dispose();
    _fingerDown.dispose();
    _flying.dispose();
    _hold.dispose();
    super.dispose();
  }

  void _syncHold() {
    if (_disposed || !mounted) return;
    _hold.value = _fingerDown.value || _flying.value;
  }

  bool get _shortLandscape {
    final size = MediaQuery.sizeOf(context);
    return size.width > size.height && size.height < RelayLayout.compactHeight;
  }

  TasteDeckController get _controller =>
      ref.read(tasteDeckProvider(widget.deckKey).notifier);

  void _record(TasteAnswer answer) {
    final before = widget.deck.answered;
    _controller.answer(answer);
    final after = ref.read(tasteDeckProvider(widget.deckKey));
    final reached =
        !widget.membership.paused &&
        _reached == 0 &&
        before < neededAnswers &&
        after is TasteDeck &&
        after.answered >= neededAnswers;
    if (reached) {
      _flying.value = false;
      _syncHold();
      setState(() {
        _reached = 1;
        _after20 = true;
      });
    }
    if (reached || _shortLandscape) {
      WidgetsBinding.instance.addPostFrameCallback((_) {
        if (mounted && _scroll.hasClients) _scroll.jumpTo(0);
      });
    }
  }

  void _answer(TasteAnswer answer) => _cards.currentState?.answer(answer);
  void _undo() => _cards.currentState?.undo();

  Future<void> _retry() async {
    final result = await _controller.retry();
    if (mounted) showTasteFailure(context, result);
  }

  void _finish() {
    if (mounted) context.pushReplacementNamed(TasteRoutes.yoursName);
  }

  double _singleLineWidth(BuildContext context, String text, TextStyle? style) {
    final painter = TextPainter(
      text: TextSpan(text: text, style: style),
      textDirection: Directionality.of(context),
      textScaler: MediaQuery.textScalerOf(context),
      maxLines: 1,
    )..layout();
    final width = painter.width;
    painter.dispose();
    return width;
  }

  bool _hasRoomForPosition(
    BuildContext context,
    String title,
    String position, {
    required int iconActions,
  }) {
    if (isLargeText(context)) return false;
    final theme = Theme.of(context);
    final screenWidth = MediaQuery.sizeOf(context).width;
    final titleWidth = _singleLineWidth(
      context,
      title,
      theme.textTheme.titleLarge,
    );
    final pillWidth =
        _singleLineWidth(context, position, theme.textTheme.labelMedium) +
        RelaySpacing.md * 2 +
        RelaySpacing.lg;
    final reserved =
        RelaySize.touch +
        RelaySpacing.lg * 2 +
        RelaySpacing.sm +
        iconActions * RelaySize.touch;
    return screenWidth >= reserved + titleWidth + pillWidth;
  }

  @override
  Widget build(BuildContext context) {
    final l10n = AppLocalizations.of(context);
    final deck = widget.deck;
    final introduction = ref.watch(introductionProvider);
    // The latest card stays loaded too, for an undo.
    final last = deck.cards
        .where((card) => card.id == deck.last?.cardId)
        .firstOrNull;
    for (final card in [...deck.open.take(1 + _ahead), ?last]) {
      ref.listen(tastePictureProvider(card.picture), (_, _) {});
    }
    final unsaved = ref.watch(tasteUnsentProvider) || deck.unkept;
    final current = deck.current;
    final ready =
        current != null &&
        ref.watch(
          tastePictureProvider(current.picture)
              .select((picture) => picture.hasValue),
        );
    final canFind =
        deck.answered >= neededAnswers &&
        HubState.canFind(widget.membership, introduction);
    final note = deck.finished && canFind ? l10n.tasteLastCardNext : null;
    final large = isLargeText(context);
    final above = large || _shortLandscape;
    final appBarIcons =
        (!_after20 && unsaved ? 1 : 0) + (!_after20 && (above || _low) ? 2 : 0);
    final position = l10n.tastePositionShort(deck.position, deck.cards.length);
    return Listener(
      behavior: HitTestBehavior.translucent,
      onPointerDown: (event) {
        _pointers.add(event.pointer);
        _fingerDown.value = true;
        _syncHold();
      },
      onPointerUp: (event) {
        _pointers.remove(event.pointer);
        _fingerDown.value = _pointers.isNotEmpty;
        _syncHold();
      },
      onPointerCancel: (event) {
        _pointers.remove(event.pointer);
        _fingerDown.value = _pointers.isNotEmpty;
        _syncHold();
      },
      child: RelayScaffold(
        title: l10n.tasteDeckOpen,
        topBanner: DeckNews(
          widget.topBanner,
          quiet: _after20 && !unsaved,
          hold: _hold,
        ),
        scroll: false,
        width: RelayContentWidth.list,
        actions: [
          if (!_after20 && unsaved)
            RelayIconButton(
              icon: Icons.sync_problem_rounded,
              tooltip: l10n.tasteSendAgain,
              onPressed: _retry,
            ),
          // A low, sideways or large-text page has no room for the quiet row.
          if (!_after20 && (above || _low)) ...[
            RelayIconButton(
              icon: Icons.undo_rounded,
              tooltip: l10n.tasteUndo,
              onPressed: deck.canUndo ? _undo : null,
            ),
            RelayIconButton(
              icon: Icons.arrow_forward_rounded,
              tooltip: l10n.tasteSkip,
              onPressed: _skip,
            ),
          ],
          if (!_after20 &&
              _hasRoomForPosition(
                context,
                l10n.tasteDeckOpen,
                position,
                iconActions: appBarIcons,
              ))
            DeckPosition(position),
        ],
        child: _after20
            ? DeckAfterTwenty(
                introductions: widget.membership.introductions,
                introduction: introduction,
                unsaved: unsaved,
                spoken: _reached == 1,
                fingerDown: _fingerDown,
                onRetry: _retry,
                onBack: () => context.goNamed(TasteRoutes.hubName),
                onSettings: () => pushOnce(context, TasteRoutes.settingsName),
                onSortMore: () => setState(() => _after20 = false),
                onOpenIntroduction: () => openIntroduction(context, ref),
                onOpenChat: (conversationId) =>
                    openMatchedChat(context, conversationId),
              )
            : LayoutBuilder(
                builder: (context, constraints) => _page(
                  context,
                  constraints,
                  unsaved: unsaved,
                  ready: ready,
                  note: note,
                ),
              ),
      ),
    );
  }

  VoidCallback? get _skip =>
      widget.deck.finished ? null : () => _answer(TasteAnswer.skip);

  void _follow(bool low) {
    if (low == _low) return;
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (mounted && low != _low) setState(() => _low = low);
    });
  }

  /// Always uses the scroll view so the tree shape stays constant across
  /// height changes, filling the viewport when there is room.
  Widget _page(
    BuildContext context,
    BoxConstraints room, {
    required bool unsaved,
    required bool ready,
    required String? note,
  }) {
    final landscape = _shortLandscape;
    final above = landscape || isLargeText(context);
    final width =
        math.min(room.maxWidth, RelayLayout.formWidth) - RelaySpacing.lg * 2;
    final end = widget.deck.finished
        ? DeckEnd(note).heightAt(context, width)
        : 0.0;
    final minHeight = _heightAt(context, width, end: end, card: _minCardHeight);
    final preferredHeight = _heightAt(
      context,
      width,
      end: end,
      card: _cardHeight,
    );
    final quiet = above ? 0.0 : RelaySize.buttonRegular;
    final low = room.maxHeight < preferredHeight + quiet;
    _follow(low);
    final scrolls = landscape || room.maxHeight < minHeight;
    final page = Center(
      child: ConstrainedBox(
        constraints: const BoxConstraints(maxWidth: RelayLayout.formWidth),
        child: Padding(
          padding: const EdgeInsets.symmetric(horizontal: RelaySpacing.lg),
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: _parts(
              context,
              scrolls: scrolls,
              quietRow: !above && !low,
              sidewaysCard: math.max(
                end,
                RelaySize.illustrationCompact + RelaySpacing.xl,
              ),
              unsaved: unsaved,
              ready: ready,
              note: note,
            ),
          ),
        ),
      ),
    );
    return SingleChildScrollView(
      controller: _scroll,
      child: landscape
          ? ConstrainedBox(
              constraints: BoxConstraints(
                minHeight: math.max(_sidewaysHeight, room.maxHeight),
              ),
              child: page,
            )
          : SizedBox(height: math.max(room.maxHeight, minHeight), child: page),
    );
  }

  AnswerProgress get _progress => AnswerProgress(
    widget.deck.answered,
    widget.membership,
    finished: widget.deck.finished && widget.deck.skipped.isEmpty,
  );

  DeckWaysOn get _waysOn => DeckWaysOn(
    onShowSkipped: widget.deck.skipped.isEmpty
        ? null
        : () => _cards.currentState?.showSkipped(),
    onFinish: () => _cards.currentState?.finish(),
  );

  /// What the words of [_parts], the buttons and [card] need at [width],
  /// without the quiet row for Undo and Skip. [end] is what the words after the
  /// last card take.
  double _heightAt(
    BuildContext context,
    double width, {
    required double end,
    required double card,
  }) =>
      _progress.heightAt(context, width) +
      DeckFeedback.heightAt(context, width) +
      // The gaps between the parts.
      RelaySpacing.md +
      RelaySpacing.sm +
      RelaySpacing.lg +
      RelaySpacing.sm +
      (widget.deck.finished
          ? _waysOn.heightAt(context, width) + math.max(end, card / 2)
          : AnswerButtons.heightAt(context, width) + card);

  List<Widget> _parts(
    BuildContext context, {
    required bool scrolls,
    required bool quietRow,
    required double sidewaysCard,
    required bool unsaved,
    required bool ready,
    required String? note,
  }) {
    final l10n = AppLocalizations.of(context);
    final deck = widget.deck;
    final landscape = _shortLandscape;
    final feedback = DeckFeedback(
      deck: deck,
      unsaved: unsaved,
      onTone: _controller.toggleTone,
    );
    final cards = SwipeDeck(
      key: _cards,
      scrolls: scrolls,
      autoFinish: !_after20,
      lastNote: note,
      onBusy: (busy) {
        if (_disposed || !mounted) return;
        _flying.value = busy;
        _syncHold();
      },
      read: () => switch (ref.read(tasteDeckProvider(widget.deckKey))) {
        final TasteDeck deck => deck,
        _ => widget.deck,
      },
      onAnswer: _record,
      onUndo: _controller.undo,
      onFinished: _finish,
      onShowSkipped: _controller.showSkipped,
    );
    return [
      _progress,
      const SizedBox(height: RelaySpacing.md),
      if (!landscape) ...[feedback, const SizedBox(height: RelaySpacing.sm)],
      if (landscape)
        SizedBox(height: sidewaysCard, child: cards)
      else
        Expanded(child: cards),
      const SizedBox(height: RelaySpacing.lg),
      // The last like gets the same time for a word as any other.
      if (deck.finished)
        _waysOn
      else
        AnswerButtons(
          onPass: ready ? () => _answer(TasteAnswer.pass) : null,
          onLike: ready ? () => _answer(TasteAnswer.like) : null,
        ),
      if (quietRow)
        IntrinsicHeight(
          child: Row(
            crossAxisAlignment: CrossAxisAlignment.stretch,
            mainAxisAlignment: MainAxisAlignment.spaceBetween,
            children: [
              RelayButton(
                label: l10n.tasteUndo,
                icon: Icons.undo_rounded,
                variant: RelayButtonVariant.text,
                onPressed: deck.canUndo ? _undo : null,
              ),
              if (!deck.finished)
                RelayButton(
                  label: l10n.tasteSkip,
                  icon: Icons.arrow_forward_rounded,
                  variant: RelayButtonVariant.text,
                  onPressed: _skip,
                ),
            ],
          ),
        ),
      if (landscape) ...[const SizedBox(height: RelaySpacing.sm), feedback],
      const SizedBox(height: RelaySpacing.sm),
    ];
  }
}
