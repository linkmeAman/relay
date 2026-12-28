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
            topBanner: DeckNews(topBanner),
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

  /// The height that the card keeps: on a lower page everything scrolls.
  static const double _cardHeight = 160;

  /// The same for a phone on its side, where the page is a single column.
  static const double _sidewaysHeight = 480;

  final GlobalKey<SwipeDeckState> _cards = GlobalKey();
  final ScrollController _scroll = ScrollController();

  /// How often this visit reached the answers that an introduction needs. An
  /// undo takes the notice away; it is read out only the first time.
  int _reached = 0;

  /// The notice stays until the next card is answered or skipped, so that a
  /// small page has its room again.
  bool _notice = false;

  /// Whether the page is lower than it needs. Only the page knows its height,
  /// so the app bar follows one frame later.
  bool _low = false;

  @override
  void dispose() {
    _scroll.dispose();
    super.dispose();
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
        before < neededAnswers &&
        after is TasteDeck &&
        after.answered >= neededAnswers;
    if (reached || _notice) {
      setState(() {
        if (reached) _reached++;
        _notice = reached;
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

  @override
  Widget build(BuildContext context) {
    final l10n = AppLocalizations.of(context);
    final deck = widget.deck;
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
    final note = deck.finished && _canFind ? l10n.tasteLastCardNext : null;
    final large = isLargeText(context);
    final above = large || _shortLandscape;
    final width = MediaQuery.sizeOf(context).width;
    final position = l10n.tastePosition(deck.position, deck.cards.length);
    // Without room for both, the place in the deck is the title.
    final named =
        !unsaved &&
        !_low &&
        width >= MediaQuery.textScalerOf(context).scale(384);
    return RelayScaffold(
      title: large || (_low && unsaved)
          ? l10n.tastePositionShort(deck.position, deck.cards.length)
          : named
          ? l10n.tasteDeckOpen
          : position,
      topBanner: widget.topBanner,
      scroll: false,
      width: RelayContentWidth.list,
      actions: [
        if (unsaved)
          RelayIconButton(
            icon: Icons.sync_problem_rounded,
            tooltip: l10n.tasteSendAgain,
            onPressed: _retry,
          ),
        // A low page has no room for a row of its own: here it needs no
        // scrolling. Large words leave none for skipping either.
        if (above || _low)
          RelayIconButton(
            icon: Icons.undo_rounded,
            tooltip: l10n.tasteUndo,
            onPressed: deck.canUndo ? _undo : null,
          ),
        if (above)
          RelayIconButton(
            icon: Icons.arrow_forward_rounded,
            tooltip: l10n.tasteSkip,
            onPressed: _skip,
          ),
        if (named && !large) DeckPosition(position),
      ],
      child: LayoutBuilder(
        builder: (context, constraints) => _page(
          context,
          constraints,
          unsaved: unsaved,
          ready: ready,
          note: note,
        ),
      ),
    );
  }

  VoidCallback? get _skip =>
      widget.deck.finished ? null : () => _answer(TasteAnswer.skip);

  /// Not after the last card, where there is nothing to go on with, and not
  /// for somebody who is paused: the bar says so.
  bool get _milestone =>
      _notice &&
      widget.deck.answered >= neededAnswers &&
      !widget.deck.finished &&
      !widget.membership.paused;

  /// Whether somebody can turn up at all, now that the cards are sorted.
  bool get _canFind =>
      widget.deck.answered >= neededAnswers &&
      HubState.canFind(widget.membership, ref.watch(introductionProvider));

  void _follow(bool low) {
    if (low == _low) return;
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (mounted && low != _low) setState(() => _low = low);
    });
  }

  /// The page scrolls as a whole when it is lower than it needs.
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
    final height = _heightAt(context, width, end: end);
    final undo = above ? 0 : RelaySize.touch;
    final low = room.maxHeight < height + undo;
    _follow(low);
    final page = Center(
      child: ConstrainedBox(
        constraints: const BoxConstraints(maxWidth: RelayLayout.formWidth),
        child: Padding(
          padding: const EdgeInsets.symmetric(horizontal: RelaySpacing.lg),
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: _parts(
              context,
              scrolls: landscape || room.maxHeight < height,
              undo: !above && !low,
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
    if (landscape) {
      return SingleChildScrollView(
        controller: _scroll,
        child: ConstrainedBox(
          constraints: const BoxConstraints(minHeight: _sidewaysHeight),
          child: page,
        ),
      );
    }
    if (room.maxHeight >= height) return page;
    return SingleChildScrollView(
      controller: _scroll,
      child: SizedBox(height: height, child: page),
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

  DeckMilestone get _notedMilestone =>
      DeckMilestone(widget.membership.introductions, spoken: _reached == 1);

  /// What the words of [_parts], the buttons and a card need at [width],
  /// without the row for the undo. [end] is what the words after the last card
  /// take.
  double _heightAt(BuildContext context, double width, {required double end}) =>
      (_milestone
          ? _notedMilestone.heightAt(context, width)
          : _progress.heightAt(context, width)) +
      DeckFeedback.heightAt(context, width) +
      // The gaps between the parts.
      RelaySpacing.md +
      RelaySpacing.sm +
      RelaySpacing.lg +
      RelaySpacing.sm +
      (widget.deck.finished
          ? _waysOn.heightAt(context, width) + math.max(end, _cardHeight / 2)
          : AnswerButtons.heightAt(
                  context,
                  width,
                  showSkip: !isLargeText(context),
                ) +
                _cardHeight);

  List<Widget> _parts(
    BuildContext context, {
    required bool scrolls,
    required bool undo,
    required double sidewaysCard,
    required bool unsaved,
    required bool ready,
    required String? note,
  }) {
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
      autoFinish: !_notice,
      lastNote: note,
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
      // The notice takes the place of the bar that has just filled up, so the
      // cards and the buttons keep their room.
      if (_milestone) _notedMilestone else _progress,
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
          onSkip: _skip,
          showSkip: !isLargeText(context) && !landscape,
        ),
      if (undo)
        Center(
          child: RelayButton(
            label: AppLocalizations.of(context).tasteUndo,
            icon: Icons.undo_rounded,
            variant: RelayButtonVariant.text,
            onPressed: deck.canUndo ? _undo : null,
          ),
        ),
      if (landscape) ...[const SizedBox(height: RelaySpacing.sm), feedback],
      const SizedBox(height: RelaySpacing.sm),
    ];
  }
}
