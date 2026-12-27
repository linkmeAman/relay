import 'package:material_ui/material_ui.dart';

import '../tokens/relay_radius.dart';
import '../tokens/relay_semantic_colors.dart';

/// Decorative icon tile for a feature or sign-in step.
class RelayFeatureIcon extends StatelessWidget {
  const RelayFeatureIcon({super.key, required this.icon, required this.colors});

  final IconData icon;
  final RelayRolePair colors;

  @override
  Widget build(BuildContext context) => ExcludeSemantics(
    child: Align(
      alignment: AlignmentDirectional.centerStart,
      heightFactor: 1,
      child: Container(
        width: 56,
        height: 56,
        decoration: BoxDecoration(
          color: colors.fill,
          borderRadius: BorderRadius.circular(RelayRadius.md),
        ),
        child: Icon(icon, color: colors.on),
      ),
    ),
  );
}
