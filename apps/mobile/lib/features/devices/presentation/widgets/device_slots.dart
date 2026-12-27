import 'package:material_ui/material_ui.dart';

import '../../../../core/l10n/app_localizations.dart';
import '../../../../core/ui/tokens/relay_radius.dart';
import '../../../../core/ui/tokens/relay_semantic_colors.dart';
import '../../../../core/ui/tokens/relay_spacing.dart';

/// How many devices one account can be signed in on (UID-025).
const int _limit = 5;

/// How many of the account's places are taken: the sentence, and one segment
/// for each place, filled or hollow (`design/15` §2). A screen reader hears
/// only the sentence, which says the same.
class DeviceSlots extends StatelessWidget {
  const DeviceSlots({super.key, required this.used});

  final int used;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final scheme = theme.colorScheme;
    final taken = RelaySemanticColors.of(context).success;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        Text(
          AppLocalizations.of(context).devicesBody(used),
          style: theme.textTheme.bodyLarge?.copyWith(
            color: scheme.onSurfaceVariant,
          ),
        ),
        const SizedBox(height: RelaySpacing.md),
        Row(
          spacing: RelaySpacing.sm,
          children: [
            for (var i = 0; i < _limit; i++)
              Expanded(
                child: Container(
                  height: RelaySpacing.sm,
                  decoration: BoxDecoration(
                    color: i < used ? taken : null,
                    border: Border.all(
                      color: i < used ? taken : scheme.outline,
                    ),
                    borderRadius: BorderRadius.circular(RelayRadius.pill),
                  ),
                ),
              ),
          ],
        ),
      ],
    );
  }
}
