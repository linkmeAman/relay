import 'package:material_ui/material_ui.dart';

import '../../../../core/l10n/app_localizations.dart';
import '../../../../core/ui/tokens/relay_layout.dart';
import '../../../../core/ui/tokens/relay_radius.dart';
import '../../../../core/ui/tokens/relay_semantic_colors.dart';
import '../../../../core/ui/tokens/relay_size.dart';
import '../../../../core/ui/tokens/relay_spacing.dart';

/// Only me, or both of us.
class ReminderForChoice extends StatelessWidget {
  const ReminderForChoice({
    super.key,
    required this.shared,
    required this.onChanged,
  });

  final bool shared;
  final ValueChanged<bool>? onChanged;

  @override
  Widget build(BuildContext context) {
    final l10n = AppLocalizations.of(context);
    final onChanged = this.onChanged;
    final me = _ForCard(
      icon: Icons.person_outline_rounded,
      label: l10n.remindersOnlyMe,
      selected: !shared,
      onTap: onChanged == null ? null : () => onChanged(false),
    );
    final both = _ForCard(
      icon: Icons.people_outline_rounded,
      label: l10n.remindersBothOfUs,
      selected: shared,
      onTap: onChanged == null ? null : () => onChanged(true),
    );
    if (MediaQuery.textScalerOf(context).scale(1) >=
        RelayLayout.stackTextScale) {
      return Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        mainAxisSize: MainAxisSize.min,
        children: [
          me,
          const SizedBox(height: RelaySpacing.sm),
          both,
        ],
      );
    }
    return IntrinsicHeight(
      child: Row(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Expanded(child: me),
          const SizedBox(width: RelaySpacing.sm),
          Expanded(child: both),
        ],
      ),
    );
  }
}

class _ForCard extends StatelessWidget {
  const _ForCard({
    required this.icon,
    required this.label,
    required this.selected,
    required this.onTap,
  });

  final IconData icon;
  final String label;
  final bool selected;
  final VoidCallback? onTap;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final scheme = theme.colorScheme;
    final tile = RelaySemanticColors.of(context).iconTile;
    final foreground = selected
        ? scheme.onSecondaryContainer
        : scheme.onSurface;
    return MergeSemantics(
      child: Semantics(
        checked: selected,
        inMutuallyExclusiveGroup: true,
        child: Material(
          color: selected
              ? scheme.secondaryContainer
              : scheme.surfaceContainerLow,
          shape: RoundedRectangleBorder(
            borderRadius: BorderRadius.circular(RelayRadius.lg),
            side: BorderSide(
              color: selected ? scheme.secondary : scheme.outline,
              width: selected ? 2 : 1,
            ),
          ),
          clipBehavior: Clip.antiAlias,
          child: InkWell(
            onTap: onTap,
            child: Padding(
              padding: const EdgeInsets.all(RelaySpacing.lg),
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.start,
                mainAxisSize: MainAxisSize.min,
                children: [
                  Row(
                    mainAxisAlignment: MainAxisAlignment.spaceBetween,
                    children: [
                      Container(
                        width: RelaySize.settingsIconTile,
                        height: RelaySize.settingsIconTile,
                        decoration: BoxDecoration(
                          color: tile.fill,
                          shape: BoxShape.circle,
                        ),
                        child: Icon(
                          icon,
                          size: RelaySize.iconDense,
                          color: tile.on,
                        ),
                      ),
                      if (selected)
                        Icon(
                          Icons.check_rounded,
                          size: RelaySize.icon,
                          color: foreground,
                        ),
                    ],
                  ),
                  const SizedBox(height: RelaySpacing.sm),
                  Text(
                    label,
                    style: theme.textTheme.titleMedium?.copyWith(
                      color: foreground,
                    ),
                  ),
                ],
              ),
            ),
          ),
        ),
      ),
    );
  }
}
