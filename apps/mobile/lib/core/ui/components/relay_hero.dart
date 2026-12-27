import 'package:material_ui/material_ui.dart';

import '../tokens/relay_radius.dart';
import '../tokens/relay_semantic_colors.dart';
import '../tokens/relay_spacing.dart';

/// An area-coloured block for prominent content.
///
/// The focus ring takes the foreground of the area, and an outlined button
/// stands on a surface of its own, so that both can be seen on the fill.
class RelayHero extends StatelessWidget {
  const RelayHero({super.key, required this.colors, required this.child});

  final RelayAreaColors colors;
  final Widget child;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final largeText = MediaQuery.textScalerOf(context).scale(1) > 1.5;
    return Container(
      // Large text needs the width more than the margin.
      padding: EdgeInsets.symmetric(
        horizontal: largeText ? RelaySpacing.md : RelaySpacing.xl,
        vertical: RelaySpacing.xl,
      ),
      decoration: BoxDecoration(
        borderRadius: BorderRadius.circular(RelayRadius.lg),
        gradient: LinearGradient(
          begin: AlignmentDirectional.centerStart,
          end: AlignmentDirectional.centerEnd,
          colors: [colors.fill, colors.fillEnd],
        ),
      ),
      child: DefaultTextStyle.merge(
        style: TextStyle(color: colors.on),
        child: Theme(
          data: theme.copyWith(
            extensions: [
              ...theme.extensions.values,
              RelaySemanticColors.of(context).copyWith(focusRing: colors.on),
            ],
            outlinedButtonTheme: OutlinedButtonThemeData(
              style: OutlinedButton.styleFrom(
                backgroundColor: theme.colorScheme.surfaceContainerLow,
                foregroundColor: theme.colorScheme.onSurface,
                side: BorderSide.none,
              ).merge(theme.outlinedButtonTheme.style),
            ),
          ),
          // Inside the Theme, which brings its own icon colour.
          child: IconTheme.merge(
            data: IconThemeData(color: colors.on),
            child: child,
          ),
        ),
      ),
    );
  }
}
