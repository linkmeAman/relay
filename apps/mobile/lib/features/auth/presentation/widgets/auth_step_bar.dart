import 'package:material_ui/material_ui.dart';

import '../../../../core/l10n/app_localizations.dart';
import '../../../../core/ui/components/relay_icon_button.dart';
import '../../../../core/ui/components/relay_step_progress.dart';
import '../../../../core/ui/tokens/relay_size.dart';
import '../../../../core/ui/tokens/relay_spacing.dart';

/// The top row of a form with steps (`design/13`): the back arrow, the
/// progress and "Step 1 of 3" in words, which a screen reader hears once. It
/// takes the place of the app bar, stays there while the form scrolls, and
/// grows with the text.
class AuthStepBar extends StatelessWidget {
  const AuthStepBar({
    super.key,
    required this.step,
    required this.count,
    this.leading,
  });

  /// 1-based current step.
  final int step;
  final int count;

  /// Replaces the automatic back arrow.
  final Widget? leading;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final label = AppLocalizations.of(context).a11yStepProgress(step, count);
    final leading =
        this.leading ??
        (ModalRoute.canPopOf(context) ?? false
            ? RelayIconButton(
                icon: Icons.arrow_back_rounded,
                tooltip: MaterialLocalizations.of(context).backButtonTooltip,
                onPressed: () => Navigator.maybePop(context),
              )
            : null);
    return ConstrainedBox(
      constraints: const BoxConstraints(minHeight: RelaySize.appBar),
      child: Row(
        children: [
          // As wide as the app bar's own, so the arrow stands still.
          if (leading == null)
            const SizedBox(width: RelaySpacing.xl)
          else
            SizedBox(
              width: RelaySize.appBar,
              child: Center(child: leading),
            ),
          Expanded(
            child: RelayStepProgress(
              step: step,
              count: count,
              semanticsLabel: label,
            ),
          ),
          const SizedBox(width: RelaySpacing.md),
          // Long words in large text wrap instead of pushing the bar out.
          ConstrainedBox(
            constraints: BoxConstraints(
              maxWidth: MediaQuery.sizeOf(context).width / 2,
            ),
            child: ExcludeSemantics(
              child: Text(
                label,
                textAlign: TextAlign.end,
                style: theme.textTheme.labelMedium?.copyWith(
                  color: theme.colorScheme.onSurfaceVariant,
                ),
              ),
            ),
          ),
          const SizedBox(width: RelaySpacing.xl),
        ],
      ),
    );
  }
}
