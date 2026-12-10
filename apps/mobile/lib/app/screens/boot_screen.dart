import 'package:material_ui/material_ui.dart';

import '../../core/l10n/app_localizations.dart';
import '../../core/ui/brand/relay_splash.dart';

/// The first Flutter frame while the session restores (`design/13` §1). It
/// continues the native splash exactly: `brandSplash`, and
/// `RelayMark(size: 288)` in `brandGlyphOnSplash`, centered (`design/16`
/// §5). It has no actions; the router (P2) leaves it as soon as the session
/// status is known.
class BootScreen extends StatelessWidget {
  const BootScreen({super.key});

  @override
  Widget build(BuildContext context) {
    return Scaffold(
      body: RelaySplash(statusLabel: AppLocalizations.of(context).bootLoading),
    );
  }
}
