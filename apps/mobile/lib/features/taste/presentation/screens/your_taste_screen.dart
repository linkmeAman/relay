import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';

import '../../../../core/l10n/app_localizations.dart';
import '../../../../core/ui/brand/relay_illustration.dart';
import '../../../../core/ui/components/relay_banner.dart';
import '../../../../core/ui/components/relay_button.dart';
import '../../../../core/ui/components/relay_empty_view.dart';
import '../../../../core/ui/components/relay_scaffold.dart';
import '../../../../core/ui/components/relay_section.dart';
import '../../../../core/ui/tokens/relay_layout.dart';
import '../../../../core/ui/tokens/relay_spacing.dart';
import '../../application/taste_deck.dart';
import '../../application/taste_deck_controller.dart';
import '../../domain/taste_models.dart';
import '../taste_routes.dart';
import '../widgets/taste_actions.dart';
import '../widgets/taste_gate.dart';
import '../widgets/taste_labels.dart';
import '../widgets/taste_picture.dart';

/// What was counted, and nothing more. Only the owner of the phone sees it.
class YourTasteScreen extends ConsumerWidget {
  const YourTasteScreen({super.key, this.topBanner});

  final Widget? topBanner;

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final l10n = AppLocalizations.of(context);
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
              itemCount: 1 + deck.likes.length,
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
                      : _Liked(
                          deck.likes[index - 1],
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
        Semantics(
          header: true,
          child: Text(
            l10n.tasteLiked(deck.likes.length, deck.answered),
            style: theme.textTheme.headlineMedium,
          ),
        ),
        const SizedBox(height: RelaySpacing.xs),
        Text(
          l10n.tasteRest(
            deck.count(TasteAnswer.pass),
            deck.count(TasteAnswer.skip),
          ),
          style: quiet,
        ),
        const SizedBox(height: RelaySpacing.sm),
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
          RelaySection(
            title: l10n.tasteWords,
            children: [
              for (final (tone, count) in tones)
                MergeSemantics(
                  child: Padding(
                    padding: const EdgeInsets.all(RelaySpacing.lg),
                    child: Row(
                      children: [
                        Expanded(
                          child: Text(
                            toneLabel(l10n, tone),
                            style: theme.textTheme.bodyLarge,
                          ),
                        ),
                        const SizedBox(width: RelaySpacing.sm),
                        Text('$count', style: quiet),
                      ],
                    ),
                  ),
                ),
            ],
          ),
        ],
        if (deck.likes.isNotEmpty) ...[
          const SizedBox(height: RelaySpacing.xl),
          Semantics(
            header: true,
            child: Text(
              l10n.tasteLikedCards,
              style: theme.textTheme.titleMedium,
            ),
          ),
          const SizedBox(height: RelaySpacing.sm),
        ],
      ],
    );
  }
}

class _Liked extends StatelessWidget {
  const _Liked(this.card, {required this.onTakeBack});

  final TasteCard card;
  final ValueChanged<TasteCard> onTakeBack;

  @override
  Widget build(BuildContext context) => Padding(
    key: ValueKey('liked-${card.id}'),
    padding: const EdgeInsets.only(bottom: RelaySpacing.sm),
    child: RelaySection(
      children: [
        Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            CardRow(card),
            Align(
              alignment: AlignmentDirectional.centerEnd,
              child: RelayButton(
                label: AppLocalizations.of(context).tasteTakeBack,
                variant: RelayButtonVariant.text,
                onPressed: () => onTakeBack(card),
              ),
            ),
          ],
        ),
      ],
    ),
  );
}
