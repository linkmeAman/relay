import 'package:material_ui/material_ui.dart';

import '../../../../core/ui/components/relay_feature_icon.dart';
import '../../../../core/ui/components/relay_step_header.dart';
import '../../../../core/ui/tokens/relay_semantic_colors.dart';
import '../../../../core/ui/tokens/relay_spacing.dart';

/// The top of every signed-out form (`design/13`): the feature icon in its
/// role [colors], then the title and one or two sentences.
class AuthHeader extends StatelessWidget {
  const AuthHeader({
    super.key,
    required this.icon,
    required this.colors,
    required this.title,
    this.body,
  });

  final IconData icon;
  final RelayRolePair colors;
  final String title;
  final String? body;

  @override
  Widget build(BuildContext context) => Column(
    crossAxisAlignment: CrossAxisAlignment.start,
    children: [
      RelayFeatureIcon(icon: icon, colors: colors),
      const SizedBox(height: RelaySpacing.xl),
      RelayStepHeader(title: title, body: body),
    ],
  );
}
