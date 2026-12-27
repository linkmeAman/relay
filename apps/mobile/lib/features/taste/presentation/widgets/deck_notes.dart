import 'dart:math' as math;

import 'package:material_ui/material_ui.dart';

import '../../../../core/l10n/app_localizations.dart';
import '../../../../core/ui/brand/relay_illustration.dart';
import '../../../../core/ui/components/relay_button.dart';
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

/// In place of the cards after the last one. It never scrolls by itself: the
/// page gives it [heightAt] at least.
class DeckEnd extends StatelessWidget {
  const DeckEnd(this.note, {super.key});

  final String? note;

  static TextStyle? _title(BuildContext context) =>
      Theme.of(context).textTheme.titleLarge;
  static TextStyle? _body(BuildContext context) =>
      Theme.of(context).textTheme.bodyLarge;

  /// The height that its words take at [width].
  double heightAt(BuildContext context, double width) {
    final last = AppLocalizations.of(context).tasteLastCard;
    return textHeight(context, last, _title(context), width) +
        switch (note) {
          final note? =>
            RelaySpacing.xs + textHeight(context, note, _body(context), width),
          null => 0,
        };
  }

  @override
  Widget build(BuildContext context) => LayoutBuilder(
    builder: (context, room) => Column(
      mainAxisAlignment: MainAxisAlignment.center,
      children: [
        if (room.maxHeight >=
            RelaySize.illustration + heightAt(context, room.maxWidth))
          const RelayIllustration(kind: RelayIllustrationKind.success),
        Text(
          AppLocalizations.of(context).tasteLastCard,
          textAlign: TextAlign.center,
          style: _title(context),
        ),
        if (note case final note?) ...[
          const SizedBox(height: RelaySpacing.xs),
          Text(
            note,
            textAlign: TextAlign.center,
            style: _body(
              context,
            )?.copyWith(color: Theme.of(context).colorScheme.onSurfaceVariant),
          ),
        ],
      ],
    ),
  );
}

/// The ways on after the last card, in place of the answers.
class DeckWaysOn extends StatelessWidget {
  const DeckWaysOn({
    super.key,
    required this.onShowSkipped,
    required this.onFinish,
  });

  /// Null when no card was skipped.
  final VoidCallback? onShowSkipped;
  final VoidCallback onFinish;

  /// The height it takes at [width], with a little to spare.
  double heightAt(BuildContext context, double width) {
    final l10n = AppLocalizations.of(context);
    double button(String label) => math.max(
      RelaySize.buttonLarge,
      RelaySpacing.lg +
          textHeight(
            context,
            label,
            Theme.of(context).textTheme.titleMedium,
            width - RelaySpacing.xl * 2,
          ),
    );
    return button(l10n.tasteSeeYours) +
        (onShowSkipped == null
            ? 0
            : button(l10n.tasteShowSkipped) + RelaySpacing.sm);
  }

  @override
  Widget build(BuildContext context) {
    final l10n = AppLocalizations.of(context);
    return Column(
      spacing: RelaySpacing.sm,
      children: [
        if (onShowSkipped != null)
          RelayButton(
            label: l10n.tasteShowSkipped,
            size: RelayButtonSize.large,
            expand: true,
            onPressed: onShowSkipped,
          ),
        RelayButton(
          label: l10n.tasteSeeYours,
          size: RelayButtonSize.large,
          variant: onShowSkipped != null
              ? RelayButtonVariant.tonal
              : RelayButtonVariant.primary,
          expand: true,
          onPressed: onFinish,
        ),
      ],
    );
  }
}
