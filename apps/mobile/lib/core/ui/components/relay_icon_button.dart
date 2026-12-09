import 'package:material_ui/material_ui.dart';

import '../tokens/relay_size.dart';

enum RelayIconButtonStyle { standard, filled, tonal }

/// An icon-only button, always 48×48 dp (`design/11` §1, UID-008). The
/// [tooltip] is also its semantics label (UID-009).
class RelayIconButton extends StatelessWidget {
  const RelayIconButton({
    super.key,
    required this.icon,
    required this.tooltip,
    required this.onPressed,
    this.style = RelayIconButtonStyle.standard,
  });

  final IconData icon;
  final String tooltip;
  final VoidCallback? onPressed;
  final RelayIconButtonStyle style;

  @override
  Widget build(BuildContext context) {
    final scheme = Theme.of(context).colorScheme;
    const size = Size.square(RelaySize.touch);
    final glyph = Icon(icon, size: RelaySize.icon);
    return switch (style) {
      RelayIconButtonStyle.standard => IconButton(
        tooltip: tooltip,
        onPressed: onPressed,
        style: IconButton.styleFrom(
          minimumSize: size,
          foregroundColor: scheme.onSurfaceVariant,
        ),
        icon: glyph,
      ),
      RelayIconButtonStyle.filled => IconButton.filled(
        tooltip: tooltip,
        onPressed: onPressed,
        style: IconButton.styleFrom(
          minimumSize: size,
          backgroundColor: scheme.primary,
          foregroundColor: scheme.onPrimary,
        ),
        icon: glyph,
      ),
      RelayIconButtonStyle.tonal => IconButton.filledTonal(
        tooltip: tooltip,
        onPressed: onPressed,
        style: IconButton.styleFrom(
          minimumSize: size,
          backgroundColor: scheme.primaryContainer,
          foregroundColor: scheme.onPrimaryContainer,
        ),
        icon: glyph,
      ),
    };
  }
}
