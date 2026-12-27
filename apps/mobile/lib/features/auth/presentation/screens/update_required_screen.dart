import 'package:material_ui/material_ui.dart';

import '../../../../core/l10n/app_localizations.dart';
import '../../../../core/ui/brand/relay_mark.dart';
import '../../../../core/ui/components/relay_feature_icon.dart';
import '../../../../core/ui/components/relay_scaffold.dart';
import '../../../../core/ui/components/relay_step_header.dart';
import '../../../../core/ui/tokens/relay_semantic_colors.dart';
import '../../../../core/ui/tokens/relay_spacing.dart';

/// Blocks the app once the server refuses this version (close 4003, UID-022,
/// `design/13` §10): the update icon and what to do.
/// No actions and no back.
class UpdateRequiredScreen extends StatelessWidget {
  const UpdateRequiredScreen({super.key});

  @override
  Widget build(BuildContext context) {
    final l10n = AppLocalizations.of(context);
    return PopScope(
      canPop: false,
      child: RelayScaffold(
        showAppBar: false,
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            const SizedBox(height: RelaySpacing.xl),
            RelayFeatureIcon(
              icon: Icons.system_update_rounded,
              colors: RelaySemanticColors.of(context).iconTile,
            ),
            const SizedBox(height: RelaySpacing.xl),
            const Align(
              alignment: AlignmentDirectional.centerStart,
              child: RelayMark(size: 48),
            ),
            RelayStepHeader(
              title: l10n.errorUpdateRequired,
              body: l10n.updateRequiredBody,
            ),
          ],
        ),
      ),
    );
  }
}
