import 'package:material_ui/material_ui.dart';

import '../core/l10n/app_localizations.dart';
import '../core/ui/components/relay_banner.dart';
import '../core/ui/components/relay_scaffold.dart';

/// Placeholder shown at `/memes` while the real Memes screens are not enabled
/// (ADR-066, ADR-067). Loads no Memes data.
class MemesNotAvailableScreen extends StatelessWidget {
  const MemesNotAvailableScreen({super.key, this.topBanner});

  final Widget? topBanner;

  @override
  Widget build(BuildContext context) {
    final l10n = AppLocalizations.of(context);
    return RelayScaffold(
      title: l10n.tasteTitle,
      scrollBehindBottom: true,
      topBanner: topBanner,
      child: RelayBanner(
        message: l10n.tasteUnavailable,
        kind: RelayBannerKind.info,
      ),
    );
  }
}
