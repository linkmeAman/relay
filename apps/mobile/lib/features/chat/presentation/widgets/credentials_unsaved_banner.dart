import 'package:flutter/foundation.dart';
import 'package:material_ui/material_ui.dart';

import '../../../../core/l10n/app_localizations.dart';
import '../../../../core/ui/components/relay_banner.dart';
import '../../../../core/ui/tokens/relay_layout.dart';
import '../../../../core/ui/tokens/relay_spacing.dart';

/// Non-blocking warning shown on signed-in chat screens when rotated
/// credentials could not be persisted to secure storage (CE-042, SEC-027).
class CredentialsUnsavedBanner extends StatelessWidget {
  const CredentialsUnsavedBanner({super.key, this.unsaved});

  final ValueListenable<bool>? unsaved;

  @override
  Widget build(BuildContext context) {
    final listenable = unsaved;
    if (listenable == null) return const SizedBox.shrink();
    return ValueListenableBuilder<bool>(
      valueListenable: listenable,
      builder: (context, show, _) {
        if (!show) return const SizedBox.shrink();
        final l10n = AppLocalizations.of(context);
        return Center(
          child: ConstrainedBox(
            constraints: const BoxConstraints(maxWidth: RelayLayout.listWidth),
            child: Padding(
              padding: const EdgeInsets.only(
                left: RelaySpacing.lg,
                top: RelaySpacing.sm,
                right: RelaySpacing.lg,
              ),
              child: RelayBanner(
                message: l10n.bannerCredentialsUnsaved,
                kind: RelayBannerKind.warning,
              ),
            ),
          ),
        );
      },
    );
  }
}
