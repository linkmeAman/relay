import 'package:material_ui/material_ui.dart';

import '../tokens/relay_spacing.dart';

/// Day label in a message timeline (`design/11` §5): a centred pill in
/// `surfaceContainerHighest` with labelSmall `onSurfaceVariant` text, `md`
/// above and below, no lines.
class RelayDateChip extends StatelessWidget {
  const RelayDateChip({super.key, required this.label});

  final String label;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final scheme = theme.colorScheme;
    return Padding(
      padding: const EdgeInsets.symmetric(vertical: RelaySpacing.md),
      child: Center(
        child: Semantics(
          header: true,
          child: Container(
            padding: const EdgeInsets.symmetric(
              horizontal: RelaySpacing.md,
              vertical: RelaySpacing.xs,
            ),
            decoration: ShapeDecoration(
              color: scheme.surfaceContainerHighest,
              shape: const StadiumBorder(),
            ),
            child: Text(
              label,
              textAlign: TextAlign.center,
              style: theme.textTheme.labelSmall?.copyWith(
                color: scheme.onSurfaceVariant,
              ),
            ),
          ),
        ),
      ),
    );
  }
}
