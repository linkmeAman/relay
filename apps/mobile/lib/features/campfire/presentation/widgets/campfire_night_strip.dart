import 'dart:math' as math;

import 'package:material_ui/material_ui.dart';

import '../../../../core/l10n/app_localizations.dart';
import '../../../../core/ui/tokens/relay_radius.dart';
import '../../../../core/ui/tokens/relay_semantic_colors.dart';
import '../../../../core/ui/tokens/relay_size.dart';
import '../../../../core/ui/tokens/relay_spacing.dart';
import '../../domain/campfire_game.dart';

/// Role colours for a night's strip and help row.
({Color fill, Color onFill, Color icon}) campfireNightColors(
  BuildContext context,
  CampfireNight night,
) {
  final scheme = Theme.of(context).colorScheme;
  final colors = RelaySemanticColors.of(context);
  return switch (night) {
    ClearNight() => (
      fill: scheme.tertiaryContainer,
      onFill: scheme.onTertiaryContainer,
      icon: scheme.tertiary,
    ),
    RainNight() => (
      fill: colors.iconTile.fill,
      onFill: scheme.onSurface,
      icon: colors.iconTile.on,
    ),
    WindNight() => (
      fill: colors.successContainer,
      onFill: colors.onSuccessContainer,
      icon: colors.success,
    ),
    SmokeNight() => (
      fill: scheme.secondaryContainer,
      onFill: scheme.onSecondaryContainer,
      icon: scheme.secondary,
    ),
  };
}

/// Name and sentence for a night in the strip above the board.
(String title, String body) campfireNightCopy(
  AppLocalizations l10n,
  CampfireNight night,
) => switch (night) {
  ClearNight() => (l10n.campfireNightClearTitle, l10n.campfireNightClearBody),
  RainNight() => (l10n.campfireNightRainTitle, l10n.campfireNightRainBody),
  WindNight(falling: true) => (
    l10n.campfireNightWindTitle,
    l10n.campfireNightWindFalling,
  ),
  WindNight(falling: false) => (
    l10n.campfireNightWindTitle,
    l10n.campfireNightWindRising,
  ),
  SmokeNight() => (l10n.campfireNightSmokeTitle, l10n.campfireNightSmokeBody),
};

/// The strip above a daily puzzle's board telling tonight's rule.
class CampfireNightStrip extends StatelessWidget {
  const CampfireNightStrip({
    super.key,
    required this.night,
    this.compact = false,
    this.excludeSemantics = false,
  });

  final CampfireNight night;
  final bool compact;
  final bool excludeSemantics;

  @override
  Widget build(BuildContext context) {
    final l10n = AppLocalizations.of(context);
    final theme = Theme.of(context);
    final palette = campfireNightColors(context, night);
    final (title, body) = campfireNightCopy(l10n, night);
    final tileSize = compact ? RelayAvatarSize.sm : RelayAvatarSize.md;
    final iconSize = compact ? RelaySize.iconDense : RelaySize.icon;
    final strip = Container(
      padding: EdgeInsets.symmetric(
        horizontal: compact ? RelaySpacing.md : RelaySpacing.lg,
        vertical: compact ? RelaySpacing.xs : RelaySpacing.md,
      ),
      decoration: BoxDecoration(
        color: palette.fill,
        borderRadius: BorderRadius.circular(RelayRadius.md),
      ),
      child: Row(
        children: [
          ExcludeSemantics(
            child: Container(
              width: tileSize,
              height: tileSize,
              decoration: BoxDecoration(
                shape: BoxShape.circle,
                color: theme.colorScheme.surfaceContainerLowest,
              ),
              alignment: Alignment.center,
              child: _NightIcon(
                night: night,
                size: iconSize,
                color: palette.icon,
              ),
            ),
          ),
          SizedBox(width: compact ? RelaySpacing.sm : RelaySpacing.md),
          Expanded(
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              mainAxisSize: MainAxisSize.min,
              children: [
                Text(
                  title,
                  style:
                      (compact
                              ? theme.textTheme.titleSmall
                              : theme.textTheme.titleMedium)
                          ?.copyWith(color: palette.onFill),
                ),
                Text(
                  body,
                  style:
                      (compact
                              ? theme.textTheme.bodySmall
                              : theme.textTheme.bodyMedium)
                          ?.copyWith(color: palette.onFill),
                ),
              ],
            ),
          ),
        ],
      ),
    );
    return ExcludeSemantics(
      excluding: excludeSemantics,
      child: excludeSemantics ? strip : MergeSemantics(child: strip),
    );
  }
}

class _NightIcon extends StatelessWidget {
  const _NightIcon({
    required this.night,
    required this.size,
    required this.color,
  });

  final CampfireNight night;
  final double size;
  final Color color;

  @override
  Widget build(BuildContext context) => switch (night) {
    ClearNight() => Icon(Icons.nights_stay_rounded, size: size, color: color),
    RainNight() => Icon(Icons.water_drop_rounded, size: size, color: color),
    WindNight(:final falling) => Directionality(
      textDirection: TextDirection.ltr,
      child: Transform.rotate(
        angle: falling ? math.pi / 4 : 3 * math.pi / 4,
        child: Icon(Icons.east_rounded, size: size, color: color),
      ),
    ),
    SmokeNight() => Icon(Icons.cloud_rounded, size: size, color: color),
  };
}
