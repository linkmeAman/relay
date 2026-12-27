import 'dart:math' as math;

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:material_ui/material_ui.dart';

import '../../../../core/l10n/app_localizations.dart';
import '../../../../core/ui/components/relay_section.dart';
import '../../../../core/ui/tokens/relay_radius.dart';
import '../../../../core/ui/tokens/relay_size.dart';
import '../../../../core/ui/tokens/relay_spacing.dart';
import '../../application/introduction_controller.dart';
import '../../application/taste_deck.dart';
import '../../domain/taste_models.dart';
import 'answer_progress.dart';
import 'cards_button.dart';
import 'hub_state.dart';
import 'taste_picture.dart';

/// The next meme, how many are left, and the way to the cards unless the main
/// button of the page leads there already.
class HubCards extends ConsumerWidget {
  const HubCards({
    super.key,
    required this.member,
    required this.deck,
    required this.answered,
    required this.room,
  });

  final TasteMember member;

  /// Null while it loads, or when that failed.
  final TasteDeck? deck;
  final int answered;

  /// Height of the page. The picture takes a part of it.
  final double room;

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final l10n = AppLocalizations.of(context);
    final theme = Theme.of(context);
    final deck = this.deck;
    final introduction = ref.watch(introductionProvider);
    final ownStep = HubState.hasOwnStep(member, introduction);
    final button = !HubState.leadsToCards(member, introduction, answered);
    final enough = answered >= neededAnswers;
    // Nothing is left to sort: the way to the cards would end at once.
    final sorted = deck != null && deck.finished && deck.skipped.isEmpty;
    if (deck == null && !button) return const SizedBox.shrink();
    return RelaySection(
      children: [
        Padding(
          padding: const EdgeInsets.all(RelaySpacing.lg),
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              if (deck?.current case final card?) ...[
                SizedBox(
                  height: math.max(RelaySize.illustrationCompact, room * 0.25),
                  child: _Preview(card),
                ),
                const SizedBox(height: RelaySpacing.md),
              ],
              if (deck != null) ...[
                Text(
                  l10n.tasteCardsLeft(deck.open.length),
                  style: theme.textTheme.titleLarge,
                ),
                const SizedBox(height: RelaySpacing.xs),
                if (!ownStep && !enough)
                  AnswerProgress(answered, member.membership)
                else if (!ownStep && !sorted)
                  Text(
                    l10n.tasteMoreHelps,
                    style: theme.textTheme.bodyMedium?.copyWith(
                      color: theme.colorScheme.onSurfaceVariant,
                    ),
                  ),
                if (button) const SizedBox(height: RelaySpacing.md),
              ],
              if (button) CardsButton(deck, quiet: ownStep),
            ],
          ),
        ),
      ],
    );
  }
}

/// The card on top, with the edge of another one behind it.
class _Preview extends StatelessWidget {
  const _Preview(this.card);

  final TasteCard card;

  @override
  Widget build(BuildContext context) => Stack(
    fit: StackFit.expand,
    children: [
      Padding(
        padding: const EdgeInsets.symmetric(horizontal: RelaySpacing.lg),
        child: DecoratedBox(
          decoration: BoxDecoration(
            color: Theme.of(context).colorScheme.surfaceContainerHighest,
            borderRadius: BorderRadius.circular(RelayRadius.lg),
          ),
        ),
      ),
      Padding(
        padding: const EdgeInsets.only(bottom: RelaySpacing.sm),
        child: Semantics(
          label: AppLocalizations.of(context)
              .tasteReadPicture(card.description),
          excludeSemantics: true,
          child: IgnorePointer(child: CardFace(card)),
        ),
      ),
    ],
  );
}
