import 'package:material_ui/material_ui.dart';

import '../../../../app/app_version.dart';
import '../../../../core/l10n/app_localizations.dart';
import '../../../../core/ui/brand/relay_mark.dart';

/// The open-source licenses (`design/15` §3): Flutter's [LicensePage] with
/// the Relay name, mark and version. The bundled Inter and Sora OFL texts
/// are listed because `main.dart` registers them with `LicenseRegistry`.
class LicensesScreen extends StatelessWidget {
  const LicensesScreen({super.key});

  /// The mark size `design/15` §3 names for the license page header.
  static const double markSize = 48;

  @override
  Widget build(BuildContext context) {
    final l10n = AppLocalizations.of(context);
    return LicensePage(
      applicationName: l10n.appTitle,
      applicationVersion: appVersion,
      applicationIcon: const RelayMark(size: markSize),
    );
  }
}
