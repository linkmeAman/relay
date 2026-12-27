import 'package:material_ui/material_ui.dart';

import '../tokens/relay_radius.dart';
import '../tokens/relay_semantic_colors.dart';
import '../tokens/relay_size.dart';
import '../tokens/relay_spacing.dart';

/// A non-chat row, e.g. in the You hub or settings (`design/11` §4): at least
/// 56 dp (72 with a subtitle), a leading icon tile (using error colors when
/// [destructive]), a bodyLarge title, a bodyMedium subtitle and
/// a trailing widget or chevron. Tappable only with [onTap].
class RelaySettingsRow extends StatelessWidget {
  const RelaySettingsRow({
    super.key,
    required this.title,
    this.subtitle,
    this.icon,
    this.trailing,
    this.onTap,
    this.destructive = false,
    this.chevron = false,
  });

  final String title;
  final String? subtitle;
  final IconData? icon;
  final Widget? trailing;
  final VoidCallback? onTap;
  final bool destructive;
  final bool chevron;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final scheme = theme.colorScheme;
    final tile = RelaySemanticColors.of(context).iconTile;
    final subtitle = this.subtitle;
    final icon = this.icon;
    final trailing =
        this.trailing ??
        (chevron
            ? Icon(
                Icons.chevron_right_rounded,
                size: RelaySize.icon,
                color: scheme.onSurfaceVariant,
              )
            : null);
    return Semantics(
      button: onTap != null,
      child: InkWell(
        onTap: onTap,
        child: ConstrainedBox(
          constraints: BoxConstraints(
            minHeight: subtitle == null
                ? RelaySize.settingsRow
                : RelaySize.settingsRowWithSubtitle,
          ),
          child: Padding(
            padding: const EdgeInsets.symmetric(
              horizontal: RelaySpacing.lg,
              vertical: RelaySpacing.sm,
            ),
            child: Row(
              children: [
                if (icon != null) ...[
                  Container(
                    width: RelaySize.settingsIconTile,
                    height: RelaySize.settingsIconTile,
                    decoration: BoxDecoration(
                      color: destructive ? scheme.error : tile.fill,
                      borderRadius: BorderRadius.circular(
                        RelayRadius.settingsIcon,
                      ),
                    ),
                    child: Icon(
                      icon,
                      size: RelaySize.iconDense,
                      color: destructive ? scheme.onError : tile.on,
                    ),
                  ),
                  const SizedBox(width: RelaySpacing.lg),
                ],
                Expanded(
                  child: Column(
                    crossAxisAlignment: CrossAxisAlignment.start,
                    mainAxisSize: MainAxisSize.min,
                    children: [
                      Text(
                        title,
                        style: theme.textTheme.bodyLarge?.copyWith(
                          color: destructive ? scheme.error : scheme.onSurface,
                        ),
                      ),
                      if (subtitle != null)
                        Text(
                          subtitle,
                          style: theme.textTheme.bodyMedium?.copyWith(
                            color: scheme.onSurfaceVariant,
                          ),
                        ),
                    ],
                  ),
                ),
                if (trailing != null) ...[
                  const SizedBox(width: RelaySpacing.sm),
                  trailing,
                ],
              ],
            ),
          ),
        ),
      ),
    );
  }
}
