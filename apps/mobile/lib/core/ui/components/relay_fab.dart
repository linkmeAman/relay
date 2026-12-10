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
    final duration = RelayMotion.of(context, RelayMotion.short);
    final target = extended ? 1.0 : 0.0;
    return TweenAnimationBuilder<double>(
      tween: Tween(begin: target, end: target),
      duration: duration,
      curve: RelayMotion.standard,
      builder: (context, expansion, _) => FloatingActionButton.extended(
        tooltip: label,
        onPressed: onPressed,
        isExtended: true,
        extendedPadding: EdgeInsets.symmetric(
          horizontal: RelaySpacing.lg + RelaySpacing.sm * expansion,
        ),
        icon: Icon(icon, size: RelaySize.icon),
        label: expansion == 0
            ? const SizedBox.shrink()
            : ClipRect(
                child: Align(
                  widthFactor: expansion,
                  child: Text(
                    label,
                    style: theme.textTheme.labelLarge?.copyWith(
                      color: theme.colorScheme.onPrimary,
                    ),
                  ),
                ),
              ),
        extendedIconLabelSpacing: RelaySpacing.sm * expansion,
      ),
    );
  }
}
