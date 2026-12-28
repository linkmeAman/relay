import 'dart:math' as math;

import 'package:material_ui/material_ui.dart';

import '../../../../core/l10n/app_localizations.dart';
import '../../../../core/ui/brand/relay_illustration.dart';
import '../../../../core/ui/components/relay_button.dart';
import '../../../../core/ui/tokens/relay_layout.dart';
import '../../../../core/ui/tokens/relay_radius.dart';
import '../../../../core/ui/tokens/relay_semantic_colors.dart';
import '../../../../core/ui/tokens/relay_size.dart';
import '../../../../core/ui/tokens/relay_spacing.dart';
import 'text_room.dart';

/// The place in the deck, at the end of the app bar.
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

/// Shown in place of the cards once after reaching the needed number of
/// answers: explains what happens next (or that introductions are off), and
/// offers to return to Memes or keep sorting.
class DeckAfterTwenty extends StatelessWidget {
  const DeckAfterTwenty({
    super.key,
    required this.introductions,
    required this.foundOrMatched,
    required this.spoken,
    required this.onBack,
    required this.onSettings,
    required this.onSortMore,
  });

  final bool introductions;
  final bool foundOrMatched;
  final bool spoken;
  final VoidCallback onBack;
  final VoidCallback onSettings;
  final VoidCallback onSortMore;

  @override
  Widget build(BuildContext context) {
    final l10n = AppLocalizations.of(context);
    final theme = Theme.of(context);
    final scheme = theme.colorScheme;
    final colors = RelaySemanticColors.of(context);
    final looking = introductions && !foundOrMatched;
    final heading = looking
        ? l10n.tasteAfter20Title
        : l10n.tasteAfter20DoneTitle;
    return LayoutBuilder(
      builder: (context, constraints) => SingleChildScrollView(
        child: ConstrainedBox(
          constraints: BoxConstraints(minHeight: constraints.maxHeight),
          child: Center(
            child: ConstrainedBox(
              constraints: const BoxConstraints(
                maxWidth: RelayLayout.formWidth,
              ),
              child: Padding(
                padding: const EdgeInsets.symmetric(
                  horizontal: RelaySpacing.lg,
                  vertical: RelaySpacing.lg,
                ),
                child: Column(
                  mainAxisAlignment: MainAxisAlignment.spaceBetween,
                  crossAxisAlignment: CrossAxisAlignment.stretch,
                  children: [
                    const SizedBox.shrink(),
                    Padding(
                      padding: const EdgeInsets.only(bottom: RelaySpacing.xl),
                      child: Column(
                        crossAxisAlignment: CrossAxisAlignment.stretch,
                        children: [
                          Center(
                            child: ExcludeSemantics(
                              child: Container(
                                width: RelaySize.buttonLarge,
                                height: RelaySize.buttonLarge,
                                alignment: Alignment.center,
                                decoration: BoxDecoration(
                                  shape: BoxShape.circle,
                                  color: colors.stepDone.fill,
                                ),
                                child: Icon(
                                  Icons.check_rounded,
                                  size: RelaySize.icon,
                                  color: colors.stepDone.on,
                                ),
                              ),
                            ),
                          ),
                          const SizedBox(height: RelaySpacing.lg),
                          Semantics(
                            header: true,
                            liveRegion: spoken,
                            child: Text(
                              heading,
                              textAlign: TextAlign.center,
                              style: theme.textTheme.headlineMedium,
                            ),
                          ),
                          const SizedBox(height: RelaySpacing.xl),
                          if (looking)
                            const _WhatHappensNext()
                          else
                            Text(
                              introductions
                                  ? l10n.tasteProgressFull
                                  : l10n.tasteAfter20OffBody,
                              textAlign: TextAlign.center,
                              style: theme.textTheme.bodyLarge?.copyWith(
                                color: scheme.onSurfaceVariant,
                              ),
                            ),
                        ],
                      ),
                    ),
                    Column(
                      crossAxisAlignment: CrossAxisAlignment.stretch,
                      spacing: RelaySpacing.sm,
                      children: [
                        RelayButton(
                          label: introductions
                              ? l10n.tasteBackToMemes
                              : l10n.tasteNextSettings,
                          size: RelayButtonSize.large,
                          expand: true,
                          onPressed: introductions ? onBack : onSettings,
                        ),
                        RelayButton(
                          label: l10n.tasteSortMore,
                          size: RelayButtonSize.large,
                          variant: RelayButtonVariant.outlined,
                          expand: true,
                          onPressed: onSortMore,
                        ),
                      ],
                    ),
                  ],
                ),
              ),
            ),
          ),
        ),
      ),
    );
  }
}

class _WhatHappensNext extends StatelessWidget {
  const _WhatHappensNext();

  @override
  Widget build(BuildContext context) {
    final l10n = AppLocalizations.of(context);
    final theme = Theme.of(context);
    final scheme = theme.colorScheme;
    final colors = RelaySemanticColors.of(context);
    final steps = [
      (
        Icons.search_rounded,
        colors.stepNow.fill,
        colors.stepNow.on,
        l10n.tasteAfter20StepOne,
      ),
      (
        Icons.waving_hand_rounded,
        scheme.secondaryContainer,
        scheme.onSecondaryContainer,
        l10n.tasteAfter20StepTwo,
      ),
      (
        Icons.chat_bubble_outline_rounded,
        colors.iconTile.fill,
        colors.iconTile.on,
        l10n.tasteAfter20StepThree,
      ),
    ];
    final line = Padding(
      // Half of RelaySize.settingsIconTile (34) minus half of 2dp thickness = 16 (lg).
      padding: const EdgeInsetsDirectional.only(start: RelaySpacing.lg),
      child: VerticalDivider(
        width: 2,
        thickness: 2,
        color: scheme.outlineVariant,
      ),
    );
    return Material(
      color: scheme.surfaceContainerLow,
      clipBehavior: Clip.antiAlias,
      shape: RoundedRectangleBorder(
        borderRadius: BorderRadius.circular(RelayRadius.lg),
        side: BorderSide(color: colors.cardBorder),
      ),
      child: Padding(
        padding: const EdgeInsets.all(RelaySpacing.lg),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            Semantics(
              header: true,
              child: Text(
                l10n.tasteAfter20NextTitle,
                style: theme.textTheme.titleMedium,
              ),
            ),
            const SizedBox(height: RelaySpacing.md),
            for (var i = 0; i < steps.length; i++) ...[
              if (i > 0) SizedBox(height: RelaySpacing.lg, child: line),
              Stack(
                children: [
                  Positioned.fill(
                    child: Column(
                      crossAxisAlignment: CrossAxisAlignment.start,
                      children: [
                        SizedBox(
                          height: RelaySpacing.lg,
                          child: i > 0 ? line : null,
                        ),
                        Expanded(
                          child: i < steps.length - 1
                              ? line
                              : const SizedBox.shrink(),
                        ),
                      ],
                    ),
                  ),
                  Row(
                    crossAxisAlignment: CrossAxisAlignment.start,
                    children: [
                      ExcludeSemantics(
                        child: Container(
                          width: RelaySize.settingsIconTile,
                          height: RelaySize.settingsIconTile,
                          alignment: Alignment.center,
                          decoration: BoxDecoration(
                            shape: BoxShape.circle,
                            color: steps[i].$2,
                          ),
                          child: Icon(
                            steps[i].$1,
                            size: RelaySize.iconDense,
                            color: steps[i].$3,
                          ),
                        ),
                      ),
                      const SizedBox(width: RelaySpacing.md),
                      Expanded(
                        child: Text(
                          steps[i].$4,
                          style: theme.textTheme.bodyMedium,
                        ),
                      ),
                    ],
                  ),
                ],
              ),
            ],
          ],
        ),
      ),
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
