import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:material_ui/material_ui.dart';

import '../../../../app/router/routes.dart';
import '../../../../core/errors/relay_error_text.dart';
import '../../../../core/errors/relay_failure.dart';
import '../../../../core/l10n/app_localizations.dart';
import '../../../../core/ui/components/relay_banner.dart';
import '../../../../core/ui/navigation/push_once.dart';
import '../../application/auth_providers.dart';
import 'server_sheet.dart';

/// The error banner of every signed-out form (`design/13`): the mapped text,
/// naming the saved server on a network failure with a "Server" action that
/// opens the sheet, and "Reset password" when too many devices are signed in.
///
/// A new failure scrolls the banner into view once, because the button that
/// caused it stays in reach far below it. A wrong code and a taken username
/// move the focus instead, and the page follows that.
class AuthFailureBanner extends ConsumerStatefulWidget {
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
  ConsumerState<AuthFailureBanner> createState() => _AuthFailureBannerState();
}

class _AuthFailureBannerState extends ConsumerState<AuthFailureBanner> {
  @override
  void initState() {
    super.initState();
    _show();
  }

  @override
  void didUpdateWidget(AuthFailureBanner oldWidget) {
    super.didUpdateWidget(oldWidget);
    if (!identical(widget.failure, oldWidget.failure)) _show();
  }

  void _show() {
    if (widget.failure.code
        case RelayErrorCode.invalidCode || RelayErrorCode.handleTaken) {
      return;
    }
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (!mounted) return;
      // Each moves the page only when needed. The start comes last, so it wins
      // for a banner higher than the visible part.
      for (final edge in [
        ScrollPositionAlignmentPolicy.keepVisibleAtEnd,
        ScrollPositionAlignmentPolicy.keepVisibleAtStart,
      ]) {
        Scrollable.ensureVisible(context, alignmentPolicy: edge);
      }
    });
  }

  @override
  Widget build(BuildContext context) {
    final l10n = AppLocalizations.of(context);
    final failure = widget.failure;
    final (String? label, VoidCallback? action) = switch (failure.code) {
      RelayErrorCode.deviceLimit => (
        l10n.actionResetPassword,
        () => pushOnce(context, AppRoutes.forgotPasswordName),
      ),
      RelayErrorCode.network => (
        l10n.actionServer,
        () => showServerSheet(context, releaseMode: widget.releaseMode),
      ),
      _ => (null, null),
    };
    return RelayBanner(
      message: relayFailureText(
        l10n,
        failure,
        serverAddress: ref.watch(savedServerUrlProvider).value,
        context: widget.errorContext,
      ),
      kind: RelayBannerKind.error,
      actionLabel: label,
      onAction: action,
    );
  }
}
