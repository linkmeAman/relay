import 'package:material_ui/material_ui.dart';

import '../tokens/relay_spacing.dart';

/// Empty state of an async screen (UID-017): an icon, a title, a short
/// explanation and an optional action.
class RelayEmptyView extends StatelessWidget {
  const RelayEmptyView({
    super.key,
    required this.icon,
    required this.title,
    this.message,
    this.action,
  });

  final IconData icon;
  final String title;
  final String? message;
  final Widget? action;

  @override
  Widget build(BuildContext context) {
    final textTheme = Theme.of(context).textTheme;
    final scheme = Theme.of(context).colorScheme;
    return Semantics(
      container: true,
      child: Padding(
        padding: const EdgeInsets.symmetric(vertical: RelaySpacing.xl),
        child: Column(
          mainAxisSize: MainAxisSize.min,
          children: [
            Icon(icon, size: RelaySpacing.xxl, color: scheme.onSurfaceVariant),
            const SizedBox(height: RelaySpacing.md),
            Text(
              title,
              style: textTheme.titleMedium,
              textAlign: TextAlign.center,
            ),
            if (message != null) ...[
              const SizedBox(height: RelaySpacing.sm),
              Text(
                message!,
                style: textTheme.bodyMedium?.copyWith(
                  color: scheme.onSurfaceVariant,
                ),
                textAlign: TextAlign.center,
              ),
            ],
            if (action != null) ...[
              const SizedBox(height: RelaySpacing.lg),
              action!,
            ],
          ],
        ),
      ),
    );
  }
}
