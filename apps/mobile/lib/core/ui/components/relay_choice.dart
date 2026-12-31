import 'package:material_ui/material_ui.dart';

import '../tokens/relay_radius.dart';
import '../tokens/relay_size.dart';
import '../tokens/relay_spacing.dart';

/// A selectable full-width row. Use [multiple] for a check instead of a radio.
class RelayChoiceRow extends StatelessWidget {
  const RelayChoiceRow({
    super.key,
    required this.label,
    required this.selected,
    required this.onTap,
    this.multiple = false,
  });

  final String label;
  final bool selected;
  final VoidCallback? onTap;
  final bool multiple;

  @override
  Widget build(BuildContext context) => _Choice(
    label: label,
    selected: selected,
    onTap: onTap,
    multiple: multiple,
    chip: false,
  );
}

/// A compact selectable choice, with a check when selected. With [expand] it
/// fills its place and looks like a button: larger text in the middle.
class RelayChoiceChip extends StatelessWidget {
  const RelayChoiceChip({
    super.key,
    required this.label,
    required this.selected,
    required this.onTap,
    this.expand = false,
  });

  final String label;
  final bool selected;
  final VoidCallback? onTap;
  final bool expand;

  @override
  Widget build(BuildContext context) => _Choice(
    label: label,
    selected: selected,
    onTap: onTap,
    multiple: true,
    chip: true,
    expand: expand,
  );
}

class _Choice extends StatelessWidget {
  const _Choice({
    required this.label,
    required this.selected,
    required this.onTap,
    required this.multiple,
    required this.chip,
    this.expand = false,
  });

  final String label;
  final bool selected;
  final VoidCallback? onTap;
  final bool multiple;
  final bool chip;
  final bool expand;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final scheme = theme.colorScheme;
    final foreground = selected ? scheme.onPrimaryContainer : scheme.onSurface;
    final side = BorderSide(
      color: selected ? scheme.primary : scheme.outline,
      width: selected ? 2 : 1,
    );
    return MergeSemantics(
      child: Semantics(
        button: chip,
        checked: chip ? null : selected,
        selected: chip ? selected : null,
        inMutuallyExclusiveGroup: !chip && !multiple,
        child: Material(
          color: selected ? scheme.primaryContainer : scheme.surface,
          shape: chip
              ? StadiumBorder(side: side)
              : RoundedRectangleBorder(
                  side: side,
                  borderRadius: BorderRadius.circular(RelayRadius.md),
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
                  vertical: RelaySpacing.sm,
                ),
                child: Row(
                  mainAxisSize: chip && !expand
                      ? MainAxisSize.min
                      : MainAxisSize.max,
                  mainAxisAlignment: expand
                      ? MainAxisAlignment.center
                      : MainAxisAlignment.start,
                  children: [
                    if (chip && selected) ...[
                      Icon(
                        Icons.check_rounded,
                        size: RelaySize.iconStatus,
                        color: foreground,
                      ),
                      const SizedBox(width: RelaySpacing.xs),
                    ],
                    if (chip)
                      Flexible(
                        child: Text(
                          label,
                          textAlign: expand ? TextAlign.center : null,
                          style:
                              (expand
                                      ? theme.textTheme.labelLarge
                                      : theme.textTheme.labelMedium)
                                  ?.copyWith(color: foreground),
                        ),
                      )
                    else
                      Expanded(
                        child: Text(
                          label,
                          style: theme.textTheme.bodyLarge?.copyWith(
                            color: foreground,
                          ),
                        ),
                      ),
                    if (!chip) ...[
                      const SizedBox(width: RelaySpacing.sm),
                      Icon(
                        multiple
                            ? (selected
                                  ? Icons.check_box
                                  : Icons.check_box_outline_blank)
                            : (selected
                                  ? Icons.radio_button_checked
                                  : Icons.radio_button_unchecked),
                        color: foreground,
                        size: RelaySize.icon,
                      ),
                    ],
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
