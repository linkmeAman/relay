import 'package:material_ui/material_ui.dart';

import '../motion/relay_motion.dart';
import '../tokens/relay_size.dart';
import '../tokens/relay_spacing.dart';

/// The extended "New chat" FAB in ember (`design/11` §1): pill shaped,
/// 56 dp tall, elevation level 3. When [extended] turns false the label
/// collapses over `RelayMotion.short` (instantly under reduced motion). The
/// tooltip, and the semantics label, are always [label].
class RelayFab extends StatelessWidget {
  const RelayFab({
    super.key,
    required this.label,
    required this.icon,
    required this.onPressed,
    this.extended = true,
  });

  final String label;
  final IconData icon;
  final VoidCallback onPressed;
  final bool extended;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    return FloatingActionButton.extended(
      tooltip: label,
      onPressed: onPressed,
      isExtended: true,
      extendedPadding: EdgeInsets.symmetric(
        horizontal: extended ? RelaySpacing.xl : RelaySpacing.lg,
      ),
      icon: Icon(icon, size: RelaySize.icon),
      label: AnimatedSize(
        duration: RelayMotion.of(context, RelayMotion.short),
        curve: RelayMotion.standard,
        child: extended
            ? Text(
                label,
                style: theme.textTheme.labelLarge?.copyWith(
                  color: theme.colorScheme.onPrimary,
                ),
              )
            : const SizedBox.shrink(),
      ),
      extendedIconLabelSpacing: extended ? RelaySpacing.sm : 0,
    );
  }
}
