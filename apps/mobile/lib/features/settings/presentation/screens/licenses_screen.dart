import 'package:material_ui/material_ui.dart';

import '../../../../core/l10n/app_localizations.dart';
import '../../../../core/ui/components/relay_scaffold.dart';

/// Placeholder for the open-source licenses route until P5 wraps Flutter's
/// `LicensePage` here (`design/15` §3).
class LicensesScreen extends StatelessWidget {
  const LicensesScreen({super.key});

  @override
  Widget build(BuildContext context) {
    final l10n = AppLocalizations.of(context);
    return RelayScaffold(title: l10n.licensesTitle, child: const SizedBox());
  }
}
