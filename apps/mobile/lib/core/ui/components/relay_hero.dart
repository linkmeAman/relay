import 'package:material_ui/material_ui.dart';

import '../tokens/relay_radius.dart';
import '../tokens/relay_semantic_colors.dart';
import '../tokens/relay_spacing.dart';

/// An area-coloured block for prominent content.
class RelayHero extends StatelessWidget {
  const RelayHero({super.key, required this.colors, required this.child});

  final RelayAreaColors colors;
  final Widget child;

  @override
  Widget build(BuildContext context) => Container(
    padding: const EdgeInsets.all(RelaySpacing.xl),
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
      child: IconTheme.merge(
        data: IconThemeData(color: colors.on),
        child: child,
      ),
    ),
  );
}
