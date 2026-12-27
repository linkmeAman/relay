import 'package:material_ui/material_ui.dart';

import '../../../../core/l10n/app_localizations.dart';
import '../../../../core/ui/brand/relay_illustration.dart';
import '../../../../core/ui/tokens/relay_radius.dart';
import '../../../../core/ui/tokens/relay_semantic_colors.dart';
import '../../../../core/ui/tokens/relay_size.dart';
import '../../../../core/ui/tokens/relay_spacing.dart';
import '../../domain/taste_models.dart';
import 'text_room.dart';

/// The place in the deck, beside the title.
class DeckPosition extends StatelessWidget {
  const DeckPosition(this.text, {super.key});

  final String text;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    return Padding(
      padding: const EdgeInsetsDirectional.only(end: RelaySpacing.lg),
      child: DecoratedBox(
        decoration: BoxDecoration(
          color: theme.colorScheme.surfaceContainerHigh,
          borderRadius: BorderRadius.circular(RelayRadius.pill),
        ),
        child: Padding(
          padding: const EdgeInsets.symmetric(
            horizontal: RelaySpacing.md,
            vertical: RelaySpacing.xs,
          ),
          child: Text(text, style: theme.textTheme.labelMedium),
        ),
      ),
    );
  }
}

/// Said once somebody has enough answers: what that means and what to do.
class DeckMilestone extends StatelessWidget {
  const DeckMilestone(this.introductions, {super.key, required this.spoken});

  final bool introductions;
  final bool spoken;

  String _text(BuildContext context) {
    final l10n = AppLocalizations.of(context);
    return introductions
        ? l10n.tasteMilestone(neededAnswers)
        : l10n.tasteMilestoneOff(neededAnswers);
  }

  /// The height it takes at [width].
  double heightAt(BuildContext context, double width) => textHeight(
    context,
    _text(context),
    Theme.of(context).textTheme.titleSmall,
    width - RelaySize.iconDense - RelaySpacing.sm,
  );

  @override
  Widget build(BuildContext context) {
    return Row(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        ExcludeSemantics(
          child: Icon(
            Icons.check_circle_rounded,
            size: RelaySize.iconDense,
            color: RelaySemanticColors.of(context).success,
          ),
        ),
        const SizedBox(width: RelaySpacing.sm),
        Expanded(
          child: Semantics(
            liveRegion: spoken,
            child: Text(
              _text(context),
              style: Theme.of(context).textTheme.titleSmall,
            ),
          ),
        ),
      ],
    );
  }
}

/// In place of the cards after the last one.
class DeckEnd extends StatelessWidget {
  const DeckEnd(this.note, {super.key, required this.room});

  final String? note;
  final double room;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final scaler = MediaQuery.textScalerOf(context);
    return Center(
      child: SingleChildScrollView(
        child: Column(
          children: [
            if (room >= RelaySize.illustration + scaler.scale(120))
              const RelayIllustration(kind: RelayIllustrationKind.success),
            Text(
              AppLocalizations.of(context).tasteLastCard,
              textAlign: TextAlign.center,
              style: theme.textTheme.titleLarge,
            ),
            if (note case final note?) ...[
              const SizedBox(height: RelaySpacing.xs),
              Text(
                note,
                textAlign: TextAlign.center,
                style: theme.textTheme.bodyLarge?.copyWith(
                  color: theme.colorScheme.onSurfaceVariant,
                ),
              ),
            ],
          ],
        ),
      ),
    );
  }
}
