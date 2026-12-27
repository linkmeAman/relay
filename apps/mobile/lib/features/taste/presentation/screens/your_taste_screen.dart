import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';

import '../../../../core/l10n/app_localizations.dart';
import '../../../../core/ui/brand/relay_illustration.dart';
import '../../../../core/ui/components/relay_banner.dart';
import '../../../../core/ui/components/relay_button.dart';
import '../../../../core/ui/components/relay_empty_view.dart';
import '../../../../core/ui/components/relay_hero.dart';
import '../../../../core/ui/components/relay_scaffold.dart';
import '../../../../core/ui/tokens/relay_layout.dart';
import '../../../../core/ui/tokens/relay_radius.dart';
import '../../../../core/ui/tokens/relay_semantic_colors.dart';
import '../../../../core/ui/tokens/relay_spacing.dart';
import '../../application/taste_deck.dart';
import '../../application/taste_deck_controller.dart';
import '../../domain/taste_models.dart';
import '../taste_routes.dart';
import '../widgets/equal_buttons.dart';
import '../widgets/taste_actions.dart';
import '../widgets/taste_gate.dart';
import '../widgets/taste_labels.dart';
import '../widgets/taste_marks.dart';
import '../widgets/taste_picture.dart';

/// What was counted, and nothing more. Only the owner of the phone sees it.
class YourTasteScreen extends ConsumerWidget {
  const YourTasteScreen({super.key, this.topBanner});

  final Widget? topBanner;

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final l10n = AppLocalizations.of(context);
    final columns = isLargeText(context) ? 1 : 2;
    return TasteGate<TasteMember>(
      title: l10n.tasteYours,
      topBanner: topBanner,
      builder: (context, member, _) {
        final provider = tasteDeckProvider(member.membership.deckKey);
        Widget message(Widget child) => TasteMessagePage(
          title: l10n.tasteYours,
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
          TasteDeck(started: false) => message(
            RelayEmptyView(
              illustration: RelayIllustrationKind.noResult,
              title: l10n.tasteNoAnswers,
              action: RelayButton(
                label: l10n.tasteDeckOpen,
                onPressed: () =>
                    context.pushReplacementNamed(TasteRoutes.deckName),
              ),
            ),
          ),
          final TasteDeck deck => RelayScaffold(
            title: l10n.tasteYours,
            topBanner: topBanner,
            scroll: false,
            child: ListView.builder(
              padding: const EdgeInsets.symmetric(
                horizontal: RelaySpacing.xl,
                vertical: RelaySpacing.lg,
              ),
              itemCount: 1 + (deck.likes.length / columns).ceil(),
              itemBuilder: (context, index) => Center(
                child: ConstrainedBox(
                  constraints: const BoxConstraints(
                    maxWidth: RelayLayout.formWidth,
                  ),
                  child: index == 0
                      ? _Counts(
                          deck: deck,
                          onRetry: () async {
                            final result = await ref
                                .read(provider.notifier)
                                .retry();
                            if (context.mounted) {
                              showTasteFailure(context, result);
                            }
                          },
                        )
                      : _LikedRow(
                          deck.likes
                              .skip((index - 1) * columns)
                              .take(columns)
                              .toList(),
                          columns: columns,
                          onTakeBack: ref.read(provider.notifier).takeBack,
                        ),
                ),
              ),
            ),
          ),
        };
      },
    );
  }
}

class _Counts extends ConsumerWidget {
  const _Counts({required this.deck, required this.onRetry});

  final TasteDeck deck;
  final VoidCallback onRetry;

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final l10n = AppLocalizations.of(context);
    final theme = Theme.of(context);
    final quiet = theme.textTheme.bodyMedium?.copyWith(
      color: theme.colorScheme.onSurfaceVariant,
    );
    final tones = [
      for (final tone in TasteTone.values)
        if (deck.toneCount(tone) case final count when count > 0) (tone, count),
    ];
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        _CountsHero(deck),
        const SizedBox(height: RelaySpacing.md),
        Text(l10n.tasteOnlyCounts, style: quiet),
        if (ref.watch(tasteUnsentProvider) || deck.unkept) ...[
          const SizedBox(height: RelaySpacing.lg),
          RelayBanner(
            message: l10n.tasteUnsaved,
            kind: RelayBannerKind.warning,
            actionLabel: l10n.actionRetry,
            onAction: onRetry,
          ),
        ],
        if (tones.isNotEmpty) ...[
          const SizedBox(height: RelaySpacing.lg),
          _title(theme, l10n.tasteWords),
          const SizedBox(height: RelaySpacing.sm),
          Wrap(
            spacing: RelaySpacing.sm,
            runSpacing: RelaySpacing.sm,
            children: [
              for (final (tone, count) in tones)
                _Word(toneLabel(l10n, tone), count),
            ],
          ),
        ],
        if (deck.likes.isNotEmpty) ...[
          const SizedBox(height: RelaySpacing.xl),
          _title(theme, l10n.tasteLikedCards),
          const SizedBox(height: RelaySpacing.sm),
        ],
      ],
    );
  }

  Widget _title(ThemeData theme, String text) => Semantics(
    header: true,
    child: Text(text, style: theme.textTheme.titleLarge),
  );
}

/// The likes among all answers, as words and as a bar.
class _CountsHero extends StatelessWidget {
  const _CountsHero(this.deck);

  final TasteDeck deck;

  @override
  Widget build(BuildContext context) {
    final l10n = AppLocalizations.of(context);
    final text = Theme.of(context).textTheme;
    final colors = RelaySemanticColors.of(context).areaMemes;
    final liked = deck.likes.length;
    return RelayHero(
      colors: colors,
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Semantics(
            header: true,
            child: Text(
              l10n.tasteLiked(liked, deck.answered),
              style: text.headlineMedium?.copyWith(color: colors.on),
            ),
          ),
          const SizedBox(height: RelaySpacing.md),
          TasteMeter(
            value: deck.answered == 0 ? 0 : liked / deck.answered,
            fill: colors.on,
            line: colors.on,
          ),
          const SizedBox(height: RelaySpacing.md),
          Text(
            l10n.tasteRest(
              deck.count(TasteAnswer.pass),
              deck.count(TasteAnswer.skip),
            ),
            style: text.titleSmall?.copyWith(color: colors.on),
          ),
        ],
      ),
    );
  }
}

/// How often one word was chosen.
class _Word extends StatelessWidget {
  const _Word(this.label, this.count);

  final String label;
  final int count;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    return MergeSemantics(
      child: DecoratedBox(
        decoration: BoxDecoration(
          color: theme.colorScheme.surfaceContainerHigh,
          borderRadius: BorderRadius.circular(RelayRadius.sm),
        ),
        child: Padding(
          padding: const EdgeInsets.symmetric(
            horizontal: RelaySpacing.md,
            vertical: RelaySpacing.sm,
          ),
          child: Row(
            mainAxisSize: MainAxisSize.min,
            children: [
              Flexible(child: Text(label, style: theme.textTheme.bodyMedium)),
              const SizedBox(width: RelaySpacing.sm),
              Text('$count', style: theme.textTheme.titleSmall),
            ],
          ),
        ),
      ),
    );
  }
}

/// Liked cards side by side, each with the way to take the answer back.
class _LikedRow extends StatelessWidget {
  const _LikedRow(
    this.cards, {
    required this.columns,
    required this.onTakeBack,
  });

  final List<TasteCard> cards;
  final int columns;
  final ValueChanged<TasteCard> onTakeBack;

  @override
  Widget build(BuildContext context) => Padding(
    padding: const EdgeInsets.only(bottom: RelaySpacing.sm),
    child: Row(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        for (var i = 0; i < columns; i += 1) ...[
          if (i > 0) const SizedBox(width: RelaySpacing.lg),
          Expanded(
            child: i < cards.length
                ? _Liked(cards[i], onTakeBack: onTakeBack)
                : const SizedBox.shrink(),
          ),
        ],
      ],
    ),
  );
}

class _Liked extends StatelessWidget {
  const _Liked(this.card, {required this.onTakeBack});

  final TasteCard card;
  final ValueChanged<TasteCard> onTakeBack;

  @override
  Widget build(BuildContext context) {
    final l10n = AppLocalizations.of(context);
    void takeBack() => onTakeBack(card);
    // One group: a screen reader reads a card and its button before the next
    // card, and the button names the card.
    return Semantics(
      key: ValueKey('liked-${card.id}'),
      container: true,
      explicitChildNodes: true,
      child: Column(
        children: [
          CardTile(card),
          Semantics(
            container: true,
            button: true,
            label: l10n.tasteTakeBackOf(card.description),
            onTap: takeBack,
            excludeSemantics: true,
            child: RelayButton(
              label: l10n.tasteTakeBack,
              icon: Icons.undo_rounded,
              variant: RelayButtonVariant.text,
              onPressed: takeBack,
            ),
          ),
        ],
      ),
    );
  }
}
