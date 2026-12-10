import 'package:material_ui/material_ui.dart';

import '../../l10n/app_localizations.dart';
import '../tokens/relay_spacing.dart';
import 'relay_step_progress.dart';

/// The headline block of an auth step (`design/11` §4): an optional
/// [RelayStepProgress], the question in headlineLarge, and a helper body in
/// bodyLarge `onSurfaceVariant`. It replaces `RelayHeader` on auth screens.
class RelayStepHeader extends StatelessWidget {
  const RelayStepHeader({
    super.key,
    required this.title,
    this.body,
    this.step,
    this.stepCount,
    this.stepLabel,
  });

  final String title;
  final String? body;
  final int? step;
  final int? stepCount;

  /// Screen-reader label of the progress; defaults to "Step 2 of 3".
  final String? stepLabel;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final step = this.step;
    final count = stepCount;
    final body = this.body;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      mainAxisSize: MainAxisSize.min,
      children: [
        if (step != null && count != null) ...[
          RelayStepProgress(
            step: step,
            count: count,
            semanticsLabel:
                stepLabel ??
                AppLocalizations.of(context).a11yStepProgress(step, count),
          ),
          const SizedBox(height: RelaySpacing.xl),
        ],
        Semantics(
          header: true,
          child: Text(title, style: theme.textTheme.headlineLarge),
        ),
        if (body != null) ...[
          const SizedBox(height: RelaySpacing.sm),
          Text(
            body,
            style: theme.textTheme.bodyLarge?.copyWith(
              color: theme.colorScheme.onSurfaceVariant,
            ),
          ),
        ],
      ],
    );
  }
}
