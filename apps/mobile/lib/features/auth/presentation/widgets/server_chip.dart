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
  if (!context.mounted) return false;
  return showServerSheet(context, releaseMode: releaseMode);
}

/// The server chip on Welcome and Sign in (`design/13` §2): the saved host
/// and port, or a warning and "Set server" when no usable server is saved.
/// Tapping it opens the Server sheet.
class ServerChip extends ConsumerWidget {
  const ServerChip({super.key, this.releaseMode = kReleaseMode});

  final bool releaseMode;

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final l10n = AppLocalizations.of(context);
    final configured = ref.watch(
      sessionControllerProvider.select((session) => session.serverConfigured),
    );
    final url = ref.watch(savedServerUrlProvider).value;
    final usable =
        configured && isUsableServerUrl(url, releaseMode: releaseMode);
    return Center(
      child: RelayButton(
        label: usable && url != null
            ? l10n.welcomeServerChip(serverHostLabel(url))
            : l10n.welcomeServerMissing,
        icon: usable ? Icons.dns_rounded : Icons.warning_rounded,
        variant: RelayButtonVariant.text,
        onPressed: () => showServerSheet(context, releaseMode: releaseMode),
      ),
    );
  }
}
