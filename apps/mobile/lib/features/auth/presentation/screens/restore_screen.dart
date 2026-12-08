import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:material_ui/material_ui.dart';

import '../../../../core/errors/relay_error_text.dart';
import '../../../../core/errors/relay_failure.dart';
import '../../../../core/l10n/app_localizations.dart';
import '../../../../core/ui/components/relay_banner.dart';
import '../../../../core/ui/components/relay_button.dart';
import '../../../../core/ui/components/relay_scaffold.dart';
import '../../../../core/ui/tokens/relay_spacing.dart';
import '../../application/session_controller.dart';

/// Shown when restoring a stored session fails with a transient error so the
/// user can retry without wiping credentials (APP3 §3).
class RestoreScreen extends ConsumerWidget {
  const RestoreScreen({super.key});

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final l10n = AppLocalizations.of(context);
    final session = ref.watch(sessionControllerProvider);
    final failure =
        session.failure ?? const RelayFailure(RelayErrorCode.network);
    return RelayScaffold(
      title: l10n.appTitle,
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          RelayBanner(
            message: relayFailureText(l10n, failure),
            kind: RelayBannerKind.error,
          ),
          const SizedBox(height: RelaySpacing.lg),
          RelayButton(
            label: l10n.actionRetry,
            loading: session.busy,
            onPressed: () =>
                ref.read(sessionControllerProvider.notifier).restore(),
          ),
        ],
      ),
    );
  }
}
