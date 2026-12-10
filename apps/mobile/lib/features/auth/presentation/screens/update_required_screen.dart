import 'package:material_ui/material_ui.dart';

import '../../../../core/l10n/app_localizations.dart';
import '../../../../core/ui/brand/relay_illustration.dart';
import '../../../../core/ui/brand/relay_mark.dart';
import '../../../../core/ui/components/relay_scaffold.dart';
import '../../../../core/ui/components/relay_step_header.dart';
import '../../../../core/ui/tokens/relay_spacing.dart';

/// The mark's size here, as on About (`design/10` §10).
const double _markSize = 48;

/// Blocks the app once the server refuses this version (close 4003, UID-022,
/// `design/13` §10): the offline illustration, the mark, and what to do.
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
            const Center(
              child: RelayIllustration(kind: RelayIllustrationKind.offline),
            ),
            const SizedBox(height: RelaySpacing.lg),
            const Align(
              alignment: AlignmentDirectional.centerStart,
              child: RelayMark(size: _markSize),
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
