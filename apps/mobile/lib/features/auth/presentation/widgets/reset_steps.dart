import 'package:material_ui/material_ui.dart';

import '../../../../core/l10n/app_localizations.dart';
import '../../../../core/ui/components/relay_section.dart';
import '../../../../core/ui/tokens/relay_semantic_colors.dart';
import '../../../../core/ui/tokens/relay_size.dart';
import '../../../../core/ui/tokens/relay_spacing.dart';

/// What resetting a password takes (`design/13` §7), as a small card with
/// numbered circles. It stands on the first page, so step 1 is the current.
class ResetSteps extends StatelessWidget {
  const ResetSteps({super.key});

  /// Forgot password, then Reset password.
  static const int count = 2;

  @override
  Widget build(BuildContext context) {
    final l10n = AppLocalizations.of(context);
    return RelaySection(
      children: [
        Padding(
          padding: const EdgeInsets.all(RelaySpacing.lg),
          child: Column(
            children: [
              _Step(number: 1, label: l10n.authResetStepCode, current: true),
              const SizedBox(height: RelaySpacing.md),
              _Step(
                number: 2,
                label: l10n.authResetStepPassword,
                current: false,
              ),
            ],
          ),
        ),
      ],
    );
  }
}

class _Step extends StatelessWidget {
  const _Step({
    required this.number,
    required this.label,
    required this.current,
  });

  final int number;
  final String label;
  final bool current;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final scheme = theme.colorScheme;
    final now = RelaySemanticColors.of(context).stepNow;
    final color = current ? scheme.onSurface : scheme.onSurfaceVariant;
    return MergeSemantics(
      child: Row(
        children: [
          Container(
            width: RelaySize.icon,
            height: RelaySize.icon,
            alignment: Alignment.center,
            decoration: BoxDecoration(
              shape: BoxShape.circle,
              color: current ? now.fill : null,
              border: current ? null : Border.all(color: scheme.outline),
            ),
            child: Text(
              '$number',
              // The circle keeps its size; the words next to it grow.
              textScaler: TextScaler.noScaling,
              style: theme.textTheme.labelMedium?.copyWith(
                color: current ? now.on : scheme.onSurfaceVariant,
              ),
            ),
          ),
          const SizedBox(width: RelaySpacing.md),
          Expanded(
            child: Text(
              label,
              style: current
                  ? theme.textTheme.titleSmall?.copyWith(color: color)
                  : theme.textTheme.bodyMedium?.copyWith(color: color),
            ),
          ),
        ],
      ),
    );
  }
}
