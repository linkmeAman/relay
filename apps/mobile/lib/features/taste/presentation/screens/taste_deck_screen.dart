import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';

import '../../../../core/l10n/app_localizations.dart';
import '../../../../core/ui/brand/relay_illustration.dart';
import '../../../../core/ui/components/relay_button.dart';
import '../../../../core/ui/components/relay_empty_view.dart';
import '../../../../core/ui/components/relay_icon_button.dart';
import '../../../../core/ui/components/relay_scaffold.dart';
import '../../../../core/ui/components/relay_step_progress.dart';
import '../../../../core/ui/tokens/relay_layout.dart';
import '../../../../core/ui/tokens/relay_size.dart';
import '../../../../core/ui/tokens/relay_spacing.dart';
import '../../application/taste_deck.dart';
import '../../application/taste_deck_controller.dart';
import '../../application/taste_pictures.dart';
import '../../domain/taste_models.dart';
import '../taste_routes.dart';
import '../widgets/equal_buttons.dart';
import '../widgets/swipe_deck.dart';
import '../widgets/taste_actions.dart';
import '../widgets/taste_chip.dart';
import '../widgets/taste_gate.dart';
import '../widgets/taste_labels.dart';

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
            introductions: member.membership.introductions,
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
    required this.introductions,
    required this.topBanner,
  });

  final TasteDeck deck;
  final TasteDeckKey deckKey;
  final bool introductions;
  final Widget? topBanner;

  @override
  ConsumerState<_DeckPage> createState() => _DeckPageState();
}

class _DeckPageState extends ConsumerState<_DeckPage> {
  /// How many pictures load ahead of the one on top.
  static const int _ahead = 3;

  /// On a lower page everything scrolls, so that the card keeps some height.
  static const double _minHeight = 480;

  final GlobalKey<SwipeDeckState> _cards = GlobalKey();
  final ScrollController _scroll = ScrollController();

  /// How often this visit reached the answers that an introduction needs. An
  /// undo takes the notice away; it is read out only the first time.
  int _reached = 0;

  /// The notice stays until the next answer, so that a small page has its room
  /// again.
  bool _notice = false;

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
    if (reached || _notice && after is TasteDeck) {
      setState(() {
        if (reached) _reached++;
        _notice = after.answered <= neededAnswers;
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
    final milestone = _notice && deck.answered >= neededAnswers;
    // The latest card stays loaded too, for an undo.
    final last = deck.cards
        .where((card) => card.id == deck.last?.cardId)
        .firstOrNull;
    for (final card in [...deck.open.take(1 + _ahead), ?last]) {
      ref.listen(tastePictureProvider(card.picture), (_, _) {});
    }
    final current = deck.current;
    final ready =
        current != null &&
        ref.watch(
          tastePictureProvider(current.picture)
              .select((picture) => picture.hasValue),
        );
    final unsaved = ref.watch(tasteUnsentProvider) || deck.unkept;
    final large = isLargeText(context);
    final landscape = _shortLandscape;
    final undo = deck.canUndo ? _undo : null;
    final skip = deck.finished ? null : () => _answer(TasteAnswer.skip);
    return RelayScaffold(
      title: large
          ? l10n.tastePositionShort(deck.position, deck.cards.length)
          : l10n.tastePosition(deck.position, deck.cards.length),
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
        // Large words leave no room for a row of their own.
        if (large || landscape) ...[
          RelayIconButton(
            icon: Icons.undo_rounded,
            tooltip: l10n.tasteUndo,
            onPressed: undo,
          ),
          RelayIconButton(
            icon: Icons.skip_next_rounded,
            tooltip: l10n.tasteSkip,
            onPressed: skip,
          ),
        ],
      ],
      child: LayoutBuilder(
        builder: (context, constraints) {
          final text = MediaQuery.textScalerOf(context);
          final height =
              _minHeight +
              (milestone ? text.scale(RelaySpacing.xxl * 5) : 0) +
              (large ? text.scale(RelaySpacing.xxl * 3) : 0);
          final low = landscape || constraints.maxHeight < height;
          final feedback = _Feedback(
            deck: deck,
            unsaved: unsaved,
            large: large,
            onTone: _controller.toggleTone,
          );
          final cards = SwipeDeck(
            key: _cards,
            scrolls: low,
            autoFinish: !milestone,
            read: () => switch (ref.read(tasteDeckProvider(widget.deckKey))) {
              final TasteDeck deck => deck,
              _ => widget.deck,
            },
            onAnswer: _record,
            onUndo: _controller.undo,
            onFinished: _finish,
            onShowSkipped: _controller.showSkipped,
          );
          final page = Center(
            child: ConstrainedBox(
              constraints: const BoxConstraints(
                maxWidth: RelayLayout.formWidth,
              ),
              child: Padding(
                padding: const EdgeInsets.symmetric(
                  horizontal: RelaySpacing.lg,
                ),
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.stretch,
                  children: [
                    _Progress(deck.answered),
                    if (milestone) ...[
                      const SizedBox(height: RelaySpacing.sm),
                      Semantics(
                        liveRegion: _reached == 1,
                        child: Text(
                          widget.introductions
                              ? l10n.tasteMilestone(neededAnswers)
                              : l10n.tasteMilestoneOff(neededAnswers),
                        ),
                      ),
                    ],
                    const SizedBox(height: RelaySpacing.sm),
                    if (!landscape) ...[
                      feedback,
                      const SizedBox(height: RelaySpacing.sm),
                    ],
                    if (landscape)
                      SizedBox(
                        height: RelaySize.illustrationCompact + RelaySpacing.xl,
                        child: cards,
                      )
                    else
                      Expanded(child: cards),
                    const SizedBox(height: RelaySpacing.md),
                    if (!large && !landscape) ...[
                      Row(
                        mainAxisAlignment: MainAxisAlignment.spaceBetween,
                        children: [
                          Flexible(
                            child: RelayButton(
                              label: l10n.tasteUndo,
                              icon: Icons.undo_rounded,
                              variant: RelayButtonVariant.text,
                              onPressed: undo,
                            ),
                          ),
                          Flexible(
                            child: RelayButton(
                              label: l10n.tasteSkip,
                              icon: Icons.skip_next_rounded,
                              variant: RelayButtonVariant.text,
                              onPressed: skip,
                            ),
                          ),
                        ],
                      ),
                      const SizedBox(height: RelaySpacing.xs),
                    ],
                    // The last like gets the same time for a word as any other.
                    if (deck.finished) ...[
                      if (deck.skipped.isNotEmpty) ...[
                        RelayButton(
                          label: l10n.tasteShowSkipped,
                          size: RelayButtonSize.large,
                          expand: true,
                          onPressed: () => _cards.currentState?.showSkipped(),
                        ),
                        const SizedBox(height: RelaySpacing.sm),
                      ],
                      RelayButton(
                        label: l10n.tasteSeeYours,
                        size: RelayButtonSize.large,
                        variant: deck.skipped.isEmpty
                            ? RelayButtonVariant.primary
                            : RelayButtonVariant.tonal,
                        expand: true,
                        onPressed: () => _cards.currentState?.finish(),
                      ),
                    ] else
                      EqualButtons(
                        no: (
                          label: l10n.tasteNotForMe,
                          icon: Icons.close_rounded,
                          chosen: false,
                          onPressed: ready
                              ? () => _answer(TasteAnswer.pass)
                              : null,
                        ),
                        yes: (
                          label: l10n.tasteLike,
                          icon: Icons.favorite_rounded,
                          chosen: false,
                          onPressed: ready
                              ? () => _answer(TasteAnswer.like)
                              : null,
                        ),
                      ),
                    if (landscape) ...[
                      const SizedBox(height: RelaySpacing.sm),
                      feedback,
                    ],
                    const SizedBox(height: RelaySpacing.lg),
                  ],
                ),
              ),
            ),
          );
          if (landscape) {
            return SingleChildScrollView(
              controller: _scroll,
              child: ConstrainedBox(
                constraints: const BoxConstraints(minHeight: _minHeight),
                child: page,
              ),
            );
          }
          return low
              ? SingleChildScrollView(
                  controller: _scroll,
                  child: SizedBox(height: height, child: page),
                )
              : page;
        },
      ),
    );
  }
}

/// The way to the answers that an introduction needs (ADR-065).
class _Progress extends StatelessWidget {
  const _Progress(this.answered);

  final int answered;

  @override
  Widget build(BuildContext context) {
    final l10n = AppLocalizations.of(context);
    final step = answered.clamp(0, neededAnswers);
    return Semantics(
      label: l10n.tasteProgress(step, neededAnswers),
      excludeSemantics: true,
      child: Row(
        children: [
          Expanded(
            child: RelayStepProgress(
              step: step,
              count: neededAnswers,
              semanticsLabel: '',
            ),
          ),
          const SizedBox(width: RelaySpacing.sm),
          Text(
            l10n.tasteProgressShort(step, neededAnswers),
            style: Theme.of(context).textTheme.labelMedium,
          ),
        ],
      ),
    );
  }
}

/// What the last step did, and after a like the optional word. Its height
/// never changes, so the cards stay where they are.
class _Feedback extends StatelessWidget {
  const _Feedback({
    required this.deck,
    required this.unsaved,
    required this.large,
    required this.onTone,
  });

  final TasteDeck deck;
  final bool unsaved;
  final bool large;
  final ValueChanged<TasteTone> onTone;

  @override
  Widget build(BuildContext context) {
    final l10n = AppLocalizations.of(context);
    final theme = Theme.of(context);
    final scaler = MediaQuery.textScalerOf(context);
    final height = large
        ? scaler.scale(RelaySpacing.xxl + RelaySpacing.lg + RelaySize.touch) +
              RelaySpacing.xs
        : scaler.scale(RelaySpacing.xxl + RelaySpacing.sm) +
              RelaySpacing.xs +
              RelaySize.touch;
    final liked = deck.last?.answer == TasteAnswer.like;
    final note = Text(
      unsaved
          ? l10n.tasteUnsaved
          : switch (deck.last?.answer) {
              null => l10n.tasteHint,
              TasteAnswer.none => l10n.tasteTakenBack,
              TasteAnswer.pass => l10n.tasteNotedPass,
              TasteAnswer.skip => l10n.tasteNotedSkip,
              TasteAnswer.like => l10n.tasteWhyLiked,
            },
      textAlign: TextAlign.center,
      style: theme.textTheme.labelMedium?.copyWith(
        color: theme.colorScheme.onSurfaceVariant,
      ),
    );
    if (!liked) {
      return SizedBox(
        height: height,
        child: Center(child: note),
      );
    }
    Widget chip(TasteTone tone) => TasteChip(
      label: toneLabel(l10n, tone),
      selected: deck.last?.tone == tone,
      onTap: () => onTone(tone),
    );
    if (large) {
      return SizedBox(
        height: height,
        child: Column(
          children: [
            note,
            const SizedBox(height: RelaySpacing.xs),
            SizedBox(
              height: scaler.scale(RelaySpacing.xl) + RelaySpacing.md,
              child: ListView(
                scrollDirection: Axis.horizontal,
                children: [
                  for (final tone in TasteTone.values) ...[
                    chip(tone),
                    const SizedBox(width: RelaySpacing.sm),
                  ],
                ],
              ),
            ),
          ],
        ),
      );
    }
    return SizedBox(
      height: height,
      child: Column(
        children: [
          note,
          const SizedBox(height: RelaySpacing.xs),
          Expanded(
            child: Row(
              mainAxisAlignment: MainAxisAlignment.center,
              children: [
                // By the length of the words.
                Flexible(flex: 5, child: chip(TasteTone.soMe)),
                const SizedBox(width: RelaySpacing.sm),
                Flexible(flex: 7, child: chip(TasteTone.darkButFunny)),
                const SizedBox(width: RelaySpacing.sm),
                Flexible(flex: 9, child: chip(TasteTone.sendingToFriend)),
              ],
            ),
          ),
        ],
      ),
    );
  }
}
