import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:material_ui/material_ui.dart';

import '../../../../core/l10n/app_localizations.dart';
import '../../../../core/ui/components/relay_button.dart';
import '../../../../core/ui/components/relay_hero.dart';
import '../../../../core/ui/tokens/relay_radius.dart';
import '../../../../core/ui/tokens/relay_semantic_colors.dart';
import '../../../../core/ui/tokens/relay_spacing.dart';
import '../../domain/taste_models.dart';
import 'hub_state.dart';
import 'person_hero.dart';
import 'taste_journey.dart';
import 'taste_picture.dart';

/// Somebody was found and waits for an answer: who it is, what both like, and
/// the way to them. It has the colour for people, unlike the block that waits.
class HubFound extends ConsumerWidget {
  const HubFound(this.introduction, {super.key, required this.spoken});

  final TasteIntroduction introduction;

  /// Whether a screen reader says the title by itself.
  final bool spoken;

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final l10n = AppLocalizations.of(context);
    final theme = Theme.of(context);
    final text = theme.textTheme;
    final colors = RelaySemanticColors.of(context).areaYou;
    final large = TasteJourney.stacks(context);
    final shared = [
      Text(
        l10n.tasteFoundBoth,
        style: text.bodyLarge?.copyWith(color: colors.on),
      ),
      const SizedBox(height: RelaySpacing.sm),
      SharedMemes(introduction.shared),
    ];
    // In one look the block has the colour of the main button, so the button
    // stands on a ground of its own, with the focus ring made for that.
    final meet = Theme(
      data: theme,
      child: DecoratedBox(
        decoration: BoxDecoration(
          color: theme.colorScheme.surface,
          borderRadius: BorderRadius.circular(RelayRadius.pill),
        ),
        child: Padding(
          padding: const EdgeInsets.all(RelaySpacing.xs),
          child: RelayButton(
            label: l10n.tasteMeet(introduction.nickname),
            size: RelayButtonSize.large,
            expand: true,
            onPressed: () => openIntroduction(context, ref),
          ),
        ),
      ),
    );
    return RelayHero(
      colors: colors,
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          const Align(
            alignment: AlignmentDirectional.centerStart,
            child: _New(),
          ),
          const SizedBox(height: RelaySpacing.sm),
          Semantics(
            header: true,
            liveRegion: spoken,
            child: Text(
              l10n.tasteFoundTitle,
              style: (large ? text.titleLarge : text.headlineSmall)?.copyWith(
                color: colors.on,
              ),
            ),
          ),
          const SizedBox(height: RelaySpacing.md),
          PersonName(introduction.nickname, color: colors.on),
          const SizedBox(height: RelaySpacing.md),
          // Large words would push the button off a small phone.
          if (large) meet,
          if (introduction.shared.isNotEmpty) ...[
            if (large) const SizedBox(height: RelaySpacing.lg),
            ...shared,
            if (!large) const SizedBox(height: RelaySpacing.lg),
          ],
          if (!large) meet,
        ],
      ),
    );
  }
}

class _New extends StatelessWidget {
  const _New();

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    return DecoratedBox(
      decoration: BoxDecoration(
        color: theme.colorScheme.surface,
        borderRadius: BorderRadius.circular(RelayRadius.pill),
      ),
      child: Padding(
        padding: const EdgeInsets.symmetric(
          horizontal: RelaySpacing.md,
          vertical: RelaySpacing.xs,
        ),
        child: Text(
          AppLocalizations.of(context).tasteFoundNew,
          style: theme.textTheme.titleSmall?.copyWith(
            color: theme.colorScheme.onSurface,
          ),
        ),
      ),
    );
  }
}

/// Up to three memes that both like, side by side. A tap shows one larger.
class SharedMemes extends StatelessWidget {
  const SharedMemes(this.cards, {super.key});

  final List<TasteCard> cards;

  @override
  Widget build(BuildContext context) => Row(
    children: [
      for (final (i, card) in cards.take(3).indexed) ...[
        if (i > 0) const SizedBox(width: RelaySpacing.sm),
        Expanded(child: CardTile(card)),
      ],
    ],
  );
}
