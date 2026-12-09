import 'package:material_ui/material_ui.dart';

import '../../../../core/l10n/app_localizations.dart';
import '../../../../core/ui/components/relay_scaffold.dart';

/// Blocks the app once the server refuses this version (close 4003, UID-022,
/// `design/13` §10). Minimal until P3; it has no actions and no back.
class UpdateRequiredScreen extends StatelessWidget {
  const UpdateRequiredScreen({super.key});

  @override
  Widget build(BuildContext context) {
    final l10n = AppLocalizations.of(context);
    return PopScope(
      canPop: false,
      child: RelayScaffold(
        title: l10n.errorUpdateRequired,
        child: Text(
          l10n.updateRequiredBody,
          style: Theme.of(context).textTheme.bodyLarge,
        ),
      ),
    );
  }
}
