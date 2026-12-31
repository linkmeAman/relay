import 'package:flutter/foundation.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:material_ui/material_ui.dart';

import '../../../../core/l10n/app_localizations.dart';
import '../../../../core/ui/components/relay_button.dart';
import '../../application/auth_providers.dart';
import '../../application/server_url_validator.dart';
import '../../application/session_controller.dart';
import 'server_sheet.dart';

/// Whether a usable server is saved: the engine has one and, in a release
/// build, it is `https` (`design/13` §2). Waits for the saved address.
Future<bool> hasUsableServer(WidgetRef ref, {required bool releaseMode}) async {
  final configured = ref.read(sessionControllerProvider).serverConfigured;
  final url = await ref.read(savedServerUrlProvider.future);
  return configured && isUsableServerUrl(url, releaseMode: releaseMode);
}

/// Makes sure a usable server is saved before sign-up or sign-in: opens the
/// Server sheet first when none is (`design/13` §2). True to continue.
Future<bool> ensureServer(
  BuildContext context,
  WidgetRef ref, {
  required bool releaseMode,
}) async {
  if (await hasUsableServer(ref, releaseMode: releaseMode)) return true;
  // A second tap while the address was read must not open the sheet twice.
  if (!context.mounted || !(ModalRoute.of(context)?.isCurrent ?? true)) {
    return false;
  }
  return showServerSheet(context, releaseMode: releaseMode);
}

/// The server chip on Welcome and Sign in (`design/13` §2): the saved host
/// and port, quieter than the actions around it, or a warning and "Set
/// server" when no usable server is saved.
/// Tapping it opens the Server sheet.
class ServerChip extends ConsumerWidget {
  const ServerChip({
    super.key,
    this.releaseMode = kReleaseMode,
    this.enabled = true,
  });

  final bool releaseMode;

  /// False while another action is in flight (e.g. sign-in), so saving a
  /// server cannot restart the shared engine mid-request.
  final bool enabled;

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final l10n = AppLocalizations.of(context);
    final configured = ref.watch(
      sessionControllerProvider.select((session) => session.serverConfigured),
    );
    final urlAsync = ref.watch(savedServerUrlProvider);
    final url = urlAsync.value;
    final usable =
        configured && isUsableServerUrl(url, releaseMode: releaseMode);
    // While the saved address loads, neither "Set server" nor a warning:
    // loading is not missing.
    if (urlAsync.isLoading && url == null) {
      return Center(
        child: RelayButton(
          label: l10n.bootLoading,
          icon: Icons.dns_rounded,
          variant: RelayButtonVariant.text,
          loading: true,
        ),
      );
    }
    final chip = Center(
      child: RelayButton(
        label: usable && url != null
            ? l10n.welcomeServerChip(serverHostLabel(url))
            : l10n.welcomeServerMissing,
        icon: usable ? Icons.dns_rounded : Icons.warning_rounded,
        variant: RelayButtonVariant.text,
        onPressed: enabled
            ? () => showServerSheet(context, releaseMode: releaseMode)
            : null,
      ),
    );
    // "Set server" has to be done first, so it looks like an action.
    if (!usable) return chip;
    final quiet = Theme.of(context).colorScheme.onSurfaceVariant;
    return TextButtonTheme(
      data: TextButtonThemeData(
        style: TextButton.styleFrom(
          foregroundColor: quiet,
          iconColor: quiet,
        ).merge(TextButtonTheme.of(context).style),
      ),
      child: chip,
    );
  }
}
