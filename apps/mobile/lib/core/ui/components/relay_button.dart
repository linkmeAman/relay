import 'package:material_ui/material_ui.dart';

import '../tokens/relay_spacing.dart';

enum RelayButtonVariant { primary, secondary, text }

/// Action button with primary, secondary and text variants (UID-005). While
/// [loading] it is disabled and shows a spinner beside the label (UID-017).
class RelayButton extends StatelessWidget {
  const RelayButton({
    super.key,
    required this.label,
    this.onPressed,
    this.loading = false,
    this.variant = RelayButtonVariant.primary,
    this.icon,
  });

  final String label;
  final VoidCallback? onPressed;
  final bool loading;
  final RelayButtonVariant variant;
  final IconData? icon;

  @override
  Widget build(BuildContext context) {
    final enabled = !loading && onPressed != null;
    final child = Row(
      mainAxisSize: MainAxisSize.min,
      children: [
        if (loading) ...[
          const SizedBox.square(
            dimension: RelaySpacing.lg,
            child: CircularProgressIndicator(strokeWidth: 2),
          ),
          const SizedBox(width: RelaySpacing.sm),
        ],
        if (icon != null && !loading) ...[
          Icon(icon, size: RelaySpacing.lg),
          const SizedBox(width: RelaySpacing.sm),
        ],
        Flexible(child: Text(label, textAlign: TextAlign.center)),
      ],
    );
    final button = switch (variant) {
      RelayButtonVariant.primary => FilledButton(
        onPressed: enabled ? onPressed : null,
        child: child,
      ),
      RelayButtonVariant.secondary => OutlinedButton(
        onPressed: enabled ? onPressed : null,
        child: child,
      ),
      RelayButtonVariant.text => TextButton(
        onPressed: enabled ? onPressed : null,
        child: child,
      ),
    };
    return ConstrainedBox(
      constraints: const BoxConstraints(
        minWidth: RelaySpacing.touchTarget,
        minHeight: RelaySpacing.touchTarget,
      ),
      child: button,
    );
  }
}
