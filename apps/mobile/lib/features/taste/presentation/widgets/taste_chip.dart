import 'package:material_ui/material_ui.dart';

import '../../../../core/ui/tokens/relay_size.dart';
import '../../../../core/ui/tokens/relay_spacing.dart';

/// A small choice. A chosen one gets a tick, not only another colour (UID-013).
class TasteChip extends StatelessWidget {
  const TasteChip({
    super.key,
    required this.label,
    required this.selected,
    required this.onTap,
  });

  final String label;
  final bool selected;
  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final scheme = theme.colorScheme;
    final colour = selected ? scheme.onPrimaryContainer : scheme.onSurface;
    return MergeSemantics(
      child: Semantics(
        button: true,
        selected: selected,
        child: Material(
          color: selected ? scheme.primaryContainer : scheme.surface,
          shape: StadiumBorder(
            side: BorderSide(
              color: selected ? scheme.primaryContainer : scheme.outline,
            ),
          ),
          clipBehavior: Clip.antiAlias,
          child: InkWell(
            onTap: onTap,
            child: ConstrainedBox(
              constraints: const BoxConstraints(
                minHeight: RelaySize.touch,
                minWidth: RelaySize.touch,
              ),
              child: Padding(
                padding: const EdgeInsets.symmetric(
                  horizontal: RelaySpacing.md,
                  vertical: RelaySpacing.xs,
                ),
                child: Row(
                  mainAxisSize: MainAxisSize.min,
                  mainAxisAlignment: MainAxisAlignment.center,
                  children: [
                    if (selected) ...[
                      Icon(
                        Icons.check_rounded,
                        size: RelaySize.iconStatus,
                        color: colour,
                      ),
                      const SizedBox(width: RelaySpacing.xs),
                    ],
                    Flexible(
                      child: Text(
                        label,
                        textAlign: TextAlign.center,
                        style: theme.textTheme.labelMedium?.copyWith(
                          color: colour,
                        ),
                      ),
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
