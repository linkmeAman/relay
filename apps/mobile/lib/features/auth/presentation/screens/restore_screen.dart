import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:material_ui/material_ui.dart';

import '../../../../core/errors/relay_error_text.dart';
import '../../../../core/errors/relay_failure.dart';
import '../../../../core/l10n/app_localizations.dart';
import '../../../../core/ui/components/relay_button.dart';
import '../../../../core/ui/components/relay_dialog.dart';
import '../../../../core/ui/components/relay_feature_icon.dart';
import '../../../../core/ui/components/relay_scaffold.dart';
import '../../../../core/ui/components/relay_step_header.dart';
import '../../../../core/ui/tokens/relay_semantic_colors.dart';
import '../../../../core/ui/tokens/relay_spacing.dart';
import '../../application/auth_providers.dart';
import '../../application/session_controller.dart';

/// Restoring a stored session failed with a transient error (`design/13`
/// §9): try again without wiping the session, or sign out, which clears it
/// even when the server is unreachable. There is no server chip: a stored
/// session belongs to its server (`ADR-033` §2).
class RestoreScreen extends ConsumerWidget {
  const RestoreScreen({super.key, this.guestEntry});

  final Widget? guestEntry;

  Future<void> _signOut(BuildContext context, WidgetRef ref) async {
    final l10n = AppLocalizations.of(context);
    final confirmed = await RelayDialog.confirm(
      context,
      title: l10n.restoreSignOutTitle,
      body: l10n.restoreSignOutBody,
      confirmLabel: l10n.actionSignOut,
      cancelLabel: l10n.actionCancel,
      destructive: true,
    );
    if (!confirmed) return;
    await ref.read(sessionControllerProvider.notifier).logout();
  }

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final l10n = AppLocalizations.of(context);
    final session = ref.watch(sessionControllerProvider);
    final failure =
        session.failure ?? const RelayFailure(RelayErrorCode.network);
    final address = ref.watch(savedServerUrlProvider).value;
    return RelayScaffold(
      showAppBar: false,
      bottomBar: Column(
        mainAxisSize: MainAxisSize.min,
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          RelayButton(
            label: l10n.actionTryAgain,
            size: RelayButtonSize.large,
            expand: true,
            loading: session.busy,
            onPressed: () {
              ref.invalidate(savedServerUrlProvider);
              ref.read(sessionControllerProvider.notifier).restore();
            },
          ),
          const SizedBox(height: RelaySpacing.sm),
          RelayButton(
            label: l10n.actionSignOut,
            variant: RelayButtonVariant.text,
            expand: true,
            onPressed: session.busy ? null : () => _signOut(context, ref),
          ),
        ],
      ),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          const SizedBox(height: RelaySpacing.xl),
          RelayFeatureIcon(
            icon: Icons.cloud_off_rounded,
            colors: RelaySemanticColors.of(context).iconTile,
          ),
          const SizedBox(height: RelaySpacing.xl),
          Semantics(
            liveRegion: true,
            child: RelayStepHeader(
              title: l10n.restoreTitle,
              body: relayFailureText(l10n, failure, serverAddress: address),
            ),
          ),
          ?guestEntry,
        ],
      ),
    );
  }
}
