import 'dart:math' as math;

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:material_ui/material_ui.dart';

import '../../../../core/l10n/app_localizations.dart';
import '../../../../core/ui/components/relay_button.dart';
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
import 'taste_marks.dart';
import 'taste_picture.dart';

/// The way to the cards, as loud as the state above it allows: the next meme
/// while sorting is the step, a card with the reason while we look, and only a
/// row once it is about somebody.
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
    final stopped = HubState.isStopped(member.membership);
    if (introduction is IntroductionMatched ||
        (!stopped && introduction is IntroductionOpen)) {
      return CardsRow(deck);
    }
    if (!stopped && answered >= neededAnswers) {
      return HubState.canFind(member.membership, introduction)
          ? _WhileYouWait(deck)
          : CardsRow(deck);
    }
    // While sorting is the next step, the main button leads to it already.
    if (deck == null && !stopped) return const SizedBox.shrink();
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
                if (stopped)
                  const SizedBox(height: RelaySpacing.md)
                else
                  AnswerProgress(answered, member.membership),
              ],
              if (stopped) CardsButton(deck, variant: RelayButtonVariant.tonal),
            ],
          ),
        ),
      ],
    );
  }
}

/// What can be done while we look, and why. Nothing has to be: no main button.
class _WhileYouWait extends StatelessWidget {
  const _WhileYouWait(this.deck);

  final TasteDeck? deck;

  @override
  Widget build(BuildContext context) {
    final l10n = AppLocalizations.of(context);
    final theme = Theme.of(context);
    final muted = theme.colorScheme.onSurfaceVariant;
    final text = theme.textTheme;
    return RelaySection(
      children: [
        Padding(
          padding: const EdgeInsets.all(RelaySpacing.lg),
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              Row(
                children: [
                  const TasteTile.icon(Icons.style_rounded),
                  const SizedBox(width: RelaySpacing.md),
                  Expanded(
                    child: Column(
                      crossAxisAlignment: CrossAxisAlignment.stretch,
                      children: [
                        Semantics(
                          header: true,
                          child: Text(
                            l10n.tasteWhileYouWait,
                            style: text.titleLarge,
                          ),
                        ),
                        if (deck case final deck?)
                          Text(
                            l10n.tasteCardsLeft(deck.open.length),
                            style: text.bodyMedium?.copyWith(color: muted),
                          ),
                      ],
                    ),
                  ),
                ],
              ),
              const SizedBox(height: RelaySpacing.md),
              // Not when nothing is left to sort.
              if (!CardsButton.leadsToCounts(deck)) ...[
                Text(
                  l10n.tasteMoreHelps,
                  style: text.bodyMedium?.copyWith(color: muted),
                ),
                const SizedBox(height: RelaySpacing.md),
              ],
              CardsButton(
                deck,
                variant: RelayButtonVariant.outlined,
                more: true,
              ),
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
