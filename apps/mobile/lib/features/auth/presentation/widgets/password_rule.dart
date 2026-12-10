import 'package:material_ui/material_ui.dart';

import '../../../../core/l10n/app_localizations.dart';
import '../../../../core/ui/tokens/relay_semantic_colors.dart';
import '../../../../core/ui/tokens/relay_size.dart';
import '../../../../core/ui/tokens/relay_spacing.dart';

/// The live password length rule (`design/13` §4.3): a check when [met],
/// an empty circle otherwise, always with its text (UID-013).
class PasswordRule extends StatelessWidget {
  const PasswordRule({super.key, required this.met});

  final bool met;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final l10n = AppLocalizations.of(context);
    final color = met
        ? RelaySemanticColors.of(context).success
        : theme.colorScheme.onSurfaceVariant;
    return Semantics(
      checked: met,
      label: l10n.passwordRuleLength,
      excludeSemantics: true,
      child: Padding(
        padding: const EdgeInsets.symmetric(horizontal: RelaySpacing.lg),
        child: Row(
          children: [
            Icon(
              met
                  ? Icons.check_circle_rounded
                  : Icons.radio_button_unchecked_rounded,
              size: RelaySize.iconStatus,
              color: color,
            ),
            const SizedBox(width: RelaySpacing.sm),
            Flexible(
              child: Text(
                l10n.passwordRuleLength,
                style: theme.textTheme.bodySmall?.copyWith(
                  color: theme.colorScheme.onSurfaceVariant,
                ),
              ),
            ),
          ],
        ),
      ),
    );
  }
}
