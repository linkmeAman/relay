import 'package:material_ui/material_ui.dart';

import '../tokens/relay_radius.dart';
import '../tokens/relay_semantic_colors.dart';
import '../tokens/relay_spacing.dart';

enum RelayBannerKind { info, success, warning, error }

/// Inline status banner. An icon always accompanies the colour so status is
/// never conveyed by colour alone (UID-013).
class RelayBanner extends StatelessWidget {
  const RelayBanner({super.key, required this.message, required this.kind});

  final String message;
  final RelayBannerKind kind;

  @override
  Widget build(BuildContext context) {
    final scheme = Theme.of(context).colorScheme;
    final semantic = RelaySemanticColors.of(context);
    final (IconData icon, Color foreground, Color background) = switch (kind) {
      RelayBannerKind.info => (
        Icons.info_outline,
        scheme.onPrimaryContainer,
        scheme.primaryContainer,
      ),
      RelayBannerKind.success => (
        Icons.check_circle_outline,
        semantic.success,
        scheme.surfaceContainerHighest,
      ),
      RelayBannerKind.warning => (
        Icons.warning_amber_outlined,
        semantic.warning,
        scheme.surfaceContainerHighest,
      ),
      RelayBannerKind.error => (
        Icons.error_outline,
        scheme.onErrorContainer,
        scheme.errorContainer,
      ),
    };
    return Semantics(
      liveRegion: true,
      child: Container(
        padding: const EdgeInsets.all(RelaySpacing.md),
        decoration: BoxDecoration(
          color: background,
          borderRadius: BorderRadius.circular(RelayRadius.medium),
        ),
        child: Row(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            Icon(icon, color: foreground, size: RelaySpacing.xl),
            const SizedBox(width: RelaySpacing.sm),
            Expanded(child: Text(message)),
          ],
        ),
      ),
    );
  }
}
