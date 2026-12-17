import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:material_ui/material_ui.dart';

import '../../../../core/l10n/app_localizations.dart';
import '../../../../core/ui/components/relay_banner.dart';
import '../../../../core/ui/tokens/relay_layout.dart';
import '../../../../core/ui/tokens/relay_spacing.dart';
import '../../application/chat_providers.dart';

/// One-time non-blocking notice shown when opening local chat storage
/// required rebuilding from a damaged database (CE-025). Reuses [RelayBanner]
/// without introducing a new visual variant (UID-040).
class StorageRecoveryBanner extends ConsumerWidget {
  const StorageRecoveryBanner({super.key});

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final outcome = ref.watch(storageRecoveryProvider);
    if (outcome == null || !outcome.recovered) return const SizedBox.shrink();
    final l10n = AppLocalizations.of(context);
    final lost = outcome.pendingLost;
    final message = lost > 0
        ? l10n.bannerStorageRecoveredLost(lost)
        : l10n.bannerStorageRecovered;
    final kind = lost > 0 ? RelayBannerKind.warning : RelayBannerKind.info;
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
            message: message,
            kind: kind,
            actionLabel: l10n.actionDismiss,
            onAction: () =>
                ref.read(storageRecoveryProvider.notifier).dismiss(),
          ),
        ),
      ),
    );
  }
}
