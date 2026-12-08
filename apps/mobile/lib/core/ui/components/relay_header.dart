import 'package:material_ui/material_ui.dart';

import '../tokens/relay_radius.dart';
import '../tokens/relay_spacing.dart';

/// Brand block at the top of the sign-in screens: a mark, the product name and
/// the task of the screen. It gives the first screen a clear anchor instead of
/// a bare form.
class RelayHeader extends StatelessWidget {
  const RelayHeader({
    super.key,
    required this.appName,
    required this.title,
    this.subtitle,
  });

  final String appName;
  final String title;
  final String? subtitle;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final scheme = theme.colorScheme;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        Row(
          children: [
            Container(
              width: RelaySpacing.xl + RelaySpacing.md,
              height: RelaySpacing.xl + RelaySpacing.md,
              decoration: BoxDecoration(
                color: scheme.primaryContainer,
                borderRadius: BorderRadius.circular(RelayRadius.medium),
              ),
              child: Icon(
                Icons.forum,
                size: RelaySpacing.xl,
                color: scheme.onPrimaryContainer,
              ),
            ),
            const SizedBox(width: RelaySpacing.sm),
            Text(
              appName,
              style: theme.textTheme.titleMedium?.copyWith(
                fontWeight: FontWeight.w600,
                color: scheme.onSurfaceVariant,
              ),
            ),
          ],
        ),
        const SizedBox(height: RelaySpacing.xl),
        Text(title, style: theme.textTheme.headlineSmall),
        if (subtitle != null) ...[
          const SizedBox(height: RelaySpacing.xs),
          Text(
            subtitle!,
            style: theme.textTheme.bodyMedium?.copyWith(
              color: scheme.onSurfaceVariant,
            ),
          ),
        ],
      ],
    );
  }
}
