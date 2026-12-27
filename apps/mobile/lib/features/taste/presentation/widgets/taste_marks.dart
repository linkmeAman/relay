import 'package:material_ui/material_ui.dart';

import '../../../../core/ui/motion/relay_motion.dart';
import '../../../../core/ui/tokens/relay_radius.dart';
import '../../../../core/ui/tokens/relay_semantic_colors.dart';
import '../../../../core/ui/tokens/relay_size.dart';
import '../../../../core/ui/tokens/relay_spacing.dart';

/// The small coloured square in front of a row, as in `RelaySettingsRow`, with
/// an icon or the number of a step. Decorative: the row says it in words.
class TasteTile extends StatelessWidget {
  const TasteTile.icon(IconData this.icon, {super.key}) : number = null;
  const TasteTile.number(int this.number, {super.key}) : icon = null;

  final IconData? icon;
  final int? number;

  @override
  Widget build(BuildContext context) {
    final colors = RelaySemanticColors.of(context).iconTile;
    return ExcludeSemantics(
      child: Container(
        width: RelaySize.settingsIconTile,
        height: RelaySize.settingsIconTile,
        alignment: Alignment.center,
        decoration: BoxDecoration(
          color: colors.fill,
          borderRadius: BorderRadius.circular(RelayRadius.settingsIcon),
        ),
        child: number == null
            ? Icon(icon, size: RelaySize.iconDense, color: colors.on)
            : Text(
                '$number',
                textScaler: TextScaler.noScaling,
                style: Theme.of(context).textTheme.titleMedium
                    ?.copyWith(color: colors.on),
              ),
      ),
    );
  }
}

/// How much of something is done, from 0 to 1. The words beside it say the
/// same, so screen readers skip it. The [line] around it makes the end visible
/// on every ground.
class TasteMeter extends StatelessWidget {
  const TasteMeter({
    super.key,
    required this.value,
    required this.fill,
    required this.line,
  });

  final double value;
  final Color fill;
  final Color line;

  @override
  Widget build(BuildContext context) => ExcludeSemantics(
    child: Container(
      height: RelaySpacing.md,
      clipBehavior: Clip.antiAlias,
      decoration: BoxDecoration(
        borderRadius: BorderRadius.circular(RelayRadius.pill),
      ),
      foregroundDecoration: BoxDecoration(
        borderRadius: BorderRadius.circular(RelayRadius.pill),
        border: Border.all(color: line),
      ),
      alignment: AlignmentDirectional.centerStart,
      child: AnimatedFractionallySizedBox(
        duration: RelayMotion.of(context, RelayMotion.medium),
        curve: RelayMotion.standard,
        widthFactor: value.clamp(0, 1),
        heightFactor: 1,
        alignment: AlignmentDirectional.centerStart,
        child: DecoratedBox(
          decoration: BoxDecoration(
            color: fill,
            borderRadius: BorderRadius.circular(RelayRadius.pill),
          ),
        ),
      ),
    ),
  );
}
