import 'package:material_ui/material_ui.dart';

import '../brand/relay_mark.dart';
import '../tokens/relay_radius.dart';
import '../tokens/relay_spacing.dart';

/// Brand block at the top of the G2 sign-in screens: a mark, the product name
/// and the task of the screen. Auth screens move to `RelayStepHeader` in P3;
/// this stays until P8 removes it if unused (`design/11` §4).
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
              width: RelaySpacing.gap([RelaySpacing.xl, RelaySpacing.md]),
              height: RelaySpacing.gap([RelaySpacing.xl, RelaySpacing.md]),
              padding: const EdgeInsets.all(RelaySpacing.sm),
              decoration: BoxDecoration(
                color: scheme.primary,
                borderRadius: BorderRadius.circular(RelayRadius.sm),
              ),
              child: RelayMark(
                size: RelaySpacing.xl,
                tight: true,
                color: scheme.onPrimary,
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
