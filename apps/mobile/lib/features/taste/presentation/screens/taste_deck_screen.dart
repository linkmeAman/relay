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
import '../../application/taste_deck.dart';
import '../../application/taste_deck_controller.dart';
import '../../application/taste_pictures.dart';
import '../../domain/taste_models.dart';
import '../taste_routes.dart';
import '../widgets/answer_buttons.dart';
import '../widgets/answer_progress.dart';
import '../widgets/deck_feedback.dart';
import '../widgets/deck_notes.dart';
import '../widgets/equal_buttons.dart';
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
    final large = isLargeText(context);
    final width = MediaQuery.sizeOf(context).width;
    final position = l10n.tastePosition(deck.position, deck.cards.length);
    // Without room for both, the place in the deck is the title.
    final named =
        !unsaved && width >= MediaQuery.textScalerOf(context).scale(384);
    return RelayScaffold(
      title: large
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
        // Large words leave no room for a row of their own.
        if (large || _shortLandscape) ...[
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
        if (named && !large) DeckPosition(position),
      ],
      child: LayoutBuilder(
        builder: (context, constraints) =>
            _page(context, constraints, unsaved: unsaved),
      ),
    );
  }

  VoidCallback? get _skip =>
      widget.deck.finished ? null : () => _answer(TasteAnswer.skip);

  bool get _milestone => _notice && widget.deck.answered >= neededAnswers;

  /// The page scrolls as a whole when it is lower than it needs.
  Widget _page(
    BuildContext context,
    BoxConstraints room, {
    required bool unsaved,
  }) {
    final landscape = _shortLandscape;
    final height = _heightAt(
      context,
      math.min(room.maxWidth, RelayLayout.formWidth) - RelaySpacing.lg * 2,
    );
    final low = landscape || room.maxHeight < height;
    final page = Center(
      child: ConstrainedBox(
        constraints: const BoxConstraints(maxWidth: RelayLayout.formWidth),
        child: Padding(
          padding: const EdgeInsets.symmetric(horizontal: RelaySpacing.lg),
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: _parts(context, low: low, unsaved: unsaved),
          ),
        ),
      ),
    );
    if (!low) return page;
    return SingleChildScrollView(
      controller: _scroll,
      child: landscape
          ? ConstrainedBox(
              constraints: const BoxConstraints(minHeight: _sidewaysHeight),
              child: page,
            )
          : SizedBox(height: height, child: page),
    );
  }

  AnswerProgress get _progress =>
      AnswerProgress(widget.deck.answered, widget.membership);

  DeckMilestone get _notedMilestone =>
      DeckMilestone(widget.membership.introductions, spoken: _reached == 1);

  /// What the words of [_parts], the buttons and a card need at [width].
  double _heightAt(BuildContext context, double width) {
    final text = MediaQuery.textScalerOf(context);
    final large = isLargeText(context);
    // Two ways on after the last card need more than the answers.
    final two = widget.deck.finished && widget.deck.skipped.isNotEmpty;
    return (_milestone
            ? _notedMilestone.heightAt(context, width)
            : _progress.heightAt(context, width)) +
        DeckFeedback.heightAt(context, width) +
        // The gaps between the parts.
        RelaySpacing.md +
        RelaySpacing.sm +
        RelaySpacing.lg +
        RelaySpacing.sm +
        AnswerButtons.heightAt(context, width, showSkip: !large) +
        (large ? 0 : RelaySize.touch) +
        (large && two ? text.scale(_cardHeight) : _cardHeight);
  }

  List<Widget> _parts(
    BuildContext context, {
    required bool low,
    required bool unsaved,
  }) {
    final deck = widget.deck;
    final landscape = _shortLandscape;
    final large = isLargeText(context);
    final feedback = DeckFeedback(
      deck: deck,
      unsaved: unsaved,
      onTone: _controller.toggleTone,
    );
    final cards = SwipeDeck(
      key: _cards,
      scrolls: low,
      autoFinish: !_milestone,
      lastNote: _lastNote(context),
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
        SizedBox(
          height: RelaySize.illustrationCompact + RelaySpacing.xl,
          child: cards,
        )
      else
        Expanded(child: cards),
      const SizedBox(height: RelaySpacing.lg),
      // The last like gets the same time for a word as any other.
      if (deck.finished) ..._waysOn(context) else _answers(large || landscape),
      if (!large && !landscape)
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

  Widget _answers(bool skipAbove) {
    final current = widget.deck.current;
    final ready =
        current != null &&
        ref.watch(
          tastePictureProvider(current.picture)
              .select((picture) => picture.hasValue),
        );
    return AnswerButtons(
      onPass: ready ? () => _answer(TasteAnswer.pass) : null,
      onLike: ready ? () => _answer(TasteAnswer.like) : null,
      onSkip: _skip,
      showSkip: !skipAbove,
    );
  }

  /// What comes after the last card, for somebody who can be introduced.
  String? _lastNote(BuildContext context) {
    final membership = widget.membership;
    return widget.deck.answered >= neededAnswers &&
            membership.introductions &&
            !membership.paused
        ? AppLocalizations.of(context).tasteLastCardNext
        : null;
  }

  List<Widget> _waysOn(BuildContext context) {
    final l10n = AppLocalizations.of(context);
    final skipped = widget.deck.skipped.isNotEmpty;
    return [
      if (skipped) ...[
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
        variant: skipped
            ? RelayButtonVariant.tonal
            : RelayButtonVariant.primary,
        expand: true,
        onPressed: () => _cards.currentState?.finish(),
      ),
    ];
  }
}
