import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:material_ui/material_ui.dart';

import '../../../../core/errors/relay_error_text.dart';
import '../../../../core/errors/relay_failure.dart';
import '../../../../core/l10n/app_localizations.dart';
import '../../../../core/ui/components/relay_banner.dart';
import '../../application/auth_providers.dart';
import 'server_sheet.dart';

/// The error banner of the code and password screens (`design/13` §4.4,
/// §6–§8): the mapped text, naming the saved server on a network failure
/// with a "Server" action that opens the sheet.
class AuthFailureBanner extends ConsumerWidget {
  const AuthFailureBanner({
    super.key,
    required this.failure,
    required this.errorContext,
    required this.releaseMode,
  });

  final RelayFailure failure;
  final RelayErrorContext errorContext;
  final bool releaseMode;

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final l10n = AppLocalizations.of(context);
    final network = failure.code == RelayErrorCode.network;
    return RelayBanner(
      message: relayFailureText(
        l10n,
        failure,
        serverAddress: ref.watch(savedServerUrlProvider).value,
        context: errorContext,
      ),
      kind: RelayBannerKind.error,
      actionLabel: network ? l10n.actionServer : null,
      onAction: network
          ? () => showServerSheet(context, releaseMode: releaseMode)
          : null,
    );
  }
}
