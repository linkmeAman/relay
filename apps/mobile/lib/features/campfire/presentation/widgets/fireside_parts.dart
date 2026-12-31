import 'package:material_ui/material_ui.dart';

import '../../../../core/errors/relay_error_text.dart';
import '../../../../core/errors/relay_failure.dart';
import '../../../../core/l10n/app_localizations.dart';
import '../../../../core/ui/components/relay_button.dart';
import '../../../../core/ui/tokens/relay_semantic_colors.dart';
import '../../../../core/ui/tokens/relay_size.dart';
import '../../../../core/ui/tokens/relay_spacing.dart';
import '../../../../core/ui/tokens/relay_typography.dart';
import '../../domain/fireside_models.dart';
import 'camp_square.dart';

/// User-facing short message for a failed fireside call (UID-041).
String firesideFailureMessage(AppLocalizations l10n, Object error) =>
    relayFailureText(
      l10n,
      error is RelayFailure
          ? error
          : const RelayFailure(RelayErrorCode.internal),
    );

/// Wraps an answer result as a live region only when [spoken] is true,
/// merging its lines so a screen reader announces it as one block.
class FiresideLiveResult extends StatelessWidget {
  const FiresideLiveResult({
    super.key,
    required this.spoken,
    required this.child,
  });

  final bool spoken;
  final Widget child;

  @override
  Widget build(BuildContext context) => spoken
      ? MergeSemantics(child: Semantics(liveRegion: true, child: child))
      : child;
}

/// Flame badge with a small question mark for the fireside card header.
class FiresideIcon extends StatelessWidget {
  const FiresideIcon({super.key});

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final scheme = theme.colorScheme;
    return ExcludeSemantics(
      child: SizedBox.square(
        dimension: RelayAvatarSize.md,
        child: Stack(
          clipBehavior: Clip.none,
          alignment: Alignment.center,
          children: [
            Container(
              width: RelayAvatarSize.md,
              height: RelayAvatarSize.md,
              decoration: BoxDecoration(
                shape: BoxShape.circle,
                color: scheme.surface,
              ),
              child: Icon(
                campfireIcon,
                size: RelaySize.icon,
                color: scheme.tertiary,
              ),
            ),
            Align(
              alignment: AlignmentDirectional.topEnd,
              child: Container(
                padding: const EdgeInsets.symmetric(
                  horizontal: RelaySpacing.xs,
                ),
                decoration: BoxDecoration(
                  shape: BoxShape.circle,
                  color: scheme.surface,
                ),
                child: Text(
                  '?',
                  style: theme.textTheme.labelSmall?.copyWith(
                    color: scheme.tertiary,
                    fontWeight: FontWeight.w700,
                  ),
                ),
              ),
            ),
          ],
        ),
      ),
    );
  }
}

/// Both people's choices in two rows, plus the match line when both picked
/// the same option.
class FiresideComparison extends StatelessWidget {
  const FiresideComparison({
    super.key,
    required this.question,
    required this.mine,
    required this.theirs,
    required this.peerName,
    this.textColor,
  });

  final FiresideQuestion question;
  final FiresidePick mine;
  final FiresidePick theirs;
  final String peerName;
  final Color? textColor;

  @override
  Widget build(BuildContext context) {
    final l10n = AppLocalizations.of(context);
    final theme = Theme.of(context);
    final color = textColor ?? theme.colorScheme.onSurface;
    final bodyStyle = theme.textTheme.bodyMedium?.copyWith(color: color);
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      mainAxisSize: MainAxisSize.min,
      children: [
        _AnswerRow(
          name: l10n.firesideYou,
          choice: firesideCapitalize(question.word(mine)),
          textColor: color,
        ),
        const SizedBox(height: RelaySpacing.sm),
        _AnswerRow(
          name: peerName,
          choice: firesideCapitalize(question.word(theirs)),
          textColor: color,
        ),
        if (mine == theirs) ...[
          const SizedBox(height: RelaySpacing.md),
          Text(l10n.firesideBothChose(question.word(mine)), style: bodyStyle),
        ],
      ],
    );
  }
}

class _AnswerRow extends StatelessWidget {
  const _AnswerRow({
    required this.name,
    required this.choice,
    required this.textColor,
  });

  final String name;
  final String choice;
  final Color textColor;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final semantic = RelaySemanticColors.of(context);
    return MergeSemantics(
      child: Wrap(
        alignment: WrapAlignment.spaceBetween,
        crossAxisAlignment: WrapCrossAlignment.center,
        spacing: RelaySpacing.md,
        runSpacing: RelaySpacing.xs,
        children: [
          Text(
            name,
            style: theme.textTheme.bodyMedium?.copyWith(color: textColor),
          ),
          Container(
            padding: const EdgeInsets.symmetric(
              horizontal: RelaySpacing.md,
              vertical: RelaySpacing.xs,
            ),
            decoration: ShapeDecoration(
              color: semantic.successContainer,
              shape: const StadiumBorder(),
            ),
            child: Text(
              choice,
              style: theme.textTheme.labelMedium?.copyWith(
                color: semantic.onSuccessContainer,
              ),
            ),
          ),
        ],
      ),
    );
  }
}

/// Two equally large buttons for a fireside question: side by side when both
/// fit on one line, and stacked under each other otherwise.
class FiresideChoiceButtons extends StatelessWidget {
  const FiresideChoiceButtons({
    super.key,
    required this.question,
    required this.sending,
    required this.onPick,
    this.onCard = true,
  });

  final FiresideQuestion question;
  final FiresidePick? sending;
  final ValueChanged<FiresidePick> onPick;
  final bool onCard;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final scheme = theme.colorScheme;
    final firstLabel = firesideCapitalize(question.first);
    final secondLabel = firesideCapitalize(question.second);
    final scaler = MediaQuery.textScalerOf(context);
    final direction = Directionality.of(context);
    final textStyle = theme.textTheme.labelLarge ?? RelayTypography.labelLarge;

    Widget buildButton(FiresidePick pick, String label) => RelayButton(
      label: label,
      variant: onCard ? RelayButtonVariant.primary : RelayButtonVariant.tonal,
      expand: true,
      loading: sending == pick,
      onPressed: sending == null ? () => onPick(pick) : null,
    );

    final firstButton = buildButton(FiresidePick.first, firstLabel);
    final secondButton = buildButton(FiresidePick.second, secondLabel);

    final Widget buttons = LayoutBuilder(
      builder: (context, constraints) {
        final sideWidth = (constraints.maxWidth - RelaySpacing.sm) / 2;
        final textWidth = sideWidth - RelaySpacing.lg * 2 - RelaySpacing.xs;
        final sideBySide =
            sideWidth >= RelaySize.touch &&
            textWidth > 0 &&
            _fitsSingleLine(
              firstLabel,
              textStyle,
              scaler,
              direction,
              textWidth,
            ) &&
            _fitsSingleLine(
              secondLabel,
              textStyle,
              scaler,
              direction,
              textWidth,
            );

        if (sideBySide) {
          return IntrinsicHeight(
            child: Row(
              crossAxisAlignment: CrossAxisAlignment.stretch,
              children: [
                Expanded(child: firstButton),
                const SizedBox(width: RelaySpacing.sm),
                Expanded(child: secondButton),
              ],
            ),
          );
        }
        return Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          mainAxisSize: MainAxisSize.min,
          children: [
            firstButton,
            const SizedBox(height: RelaySpacing.sm),
            secondButton,
          ],
        );
      },
    );

    const buttonPadding = EdgeInsets.symmetric(
      horizontal: RelaySpacing.lg,
      vertical: RelaySpacing.sm,
    );
    final baseStyle = FilledButtonTheme.of(context).style;
    final overrideStyle = onCard
        ? FilledButton.styleFrom(
            backgroundColor: scheme.surfaceContainerLowest,
            foregroundColor: scheme.onSurface,
            disabledBackgroundColor: scheme.surfaceContainerLowest.withValues(
              alpha: 0.7,
            ),
            disabledForegroundColor: scheme.onSurface.withValues(alpha: 0.6),
            padding: buttonPadding,
          )
        : FilledButton.styleFrom(padding: buttonPadding);

    return FilledButtonTheme(
      data: FilledButtonThemeData(
        style: baseStyle == null
            ? overrideStyle
            : baseStyle.merge(overrideStyle),
      ),
      child: buttons,
    );
  }

  static bool _fitsSingleLine(
    String label,
    TextStyle style,
    TextScaler scaler,
    TextDirection direction,
    double maxWidth,
  ) {
    final painter = TextPainter(
      text: TextSpan(text: label, style: style),
      textDirection: direction,
      textScaler: scaler,
      maxLines: 1,
    )..layout();
    final fits = painter.width <= maxWidth;
    painter.dispose();
    return fits;
  }
}
