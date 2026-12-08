import 'package:material_ui/material_ui.dart';

import '../tokens/relay_spacing.dart';

enum RelayMessageKind { info, success, error }

/// Inline status message. An icon always accompanies the color so status is
/// never conveyed by color alone (UID-013).
class RelayMessage extends StatelessWidget {
  const RelayMessage({
    super.key,
    required this.text,
    this.kind = RelayMessageKind.info,
  });

  final String text;
  final RelayMessageKind kind;

  @override
  Widget build(BuildContext context) {
    final scheme = Theme.of(context).colorScheme;
    final (IconData icon, Color color) = switch (kind) {
      RelayMessageKind.error => (Icons.error_outline, scheme.error),
      RelayMessageKind.success => (Icons.check_circle_outline, scheme.primary),
      RelayMessageKind.info => (Icons.info_outline, scheme.onSurfaceVariant),
    };
    return Semantics(
      liveRegion: true,
      child: Row(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Icon(icon, color: color, size: RelaySpacing.xl),
          const SizedBox(width: RelaySpacing.sm),
          Expanded(child: Text(text)),
        ],
      ),
    );
  }
}
