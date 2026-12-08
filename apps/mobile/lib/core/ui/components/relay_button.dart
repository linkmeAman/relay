import 'package:material_ui/material_ui.dart';

import '../tokens/relay_spacing.dart';

/// Primary action button with a busy state (UID-005).
class RelayButton extends StatelessWidget {
  const RelayButton({
    super.key,
    required this.label,
    this.onPressed,
    this.busy = false,
  });

  final String label;
  final VoidCallback? onPressed;
  final bool busy;

  @override
  Widget build(BuildContext context) {
    return ConstrainedBox(
      constraints: const BoxConstraints(minHeight: RelaySpacing.touchTarget),
      child: FilledButton(
        onPressed: busy ? null : onPressed,
        child: busy
            ? const SizedBox(
                height: RelaySpacing.xl,
                width: RelaySpacing.xl,
                child: CircularProgressIndicator(strokeWidth: 2),
              )
            : Text(label),
      ),
    );
  }
}
