import 'dart:async';

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';

import '../../../../app/router/routes.dart';
import '../../../../core/errors/relay_error_text.dart';
import '../../../../core/errors/relay_failure.dart';
import '../../../../core/l10n/app_localizations.dart';
import '../../../../core/ui/components/relay_dialog.dart';
import '../../../../core/ui/components/relay_settings_row.dart';
import '../../../../core/ui/components/relay_sheet.dart';
import '../../../../core/ui/components/relay_snackbar.dart';
import '../../../../core/ui/feedback/relay_haptics.dart';
import '../../../../core/ui/tokens/relay_spacing.dart';
import '../../application/taste_access_controller.dart';
import '../../application/taste_result.dart';
import '../../domain/taste_models.dart';
import '../taste_routes.dart';
import 'taste_labels.dart';

/// The text for [failure] in this area (UID-041). The general text for "not
/// found" speaks of usernames; here it means that something was closed.
String tasteFailureText(AppLocalizations l10n, RelayFailure failure) =>
    failure.code == RelayErrorCode.notFound
    ? l10n.errorStale
    : relayFailureText(l10n, failure);

/// Says why [result] did not come about; nothing for any other result.
void showTasteFailure(BuildContext context, TasteResult? result) {
  if (result is! TasteFailed || !context.mounted) return;
  RelayHaptics.error();
  RelaySnackbar.show(
    context,
    message: tasteFailureText(AppLocalizations.of(context), result.failure),
  );
}

/// Asks, leaves this membership, and goes to the first screen once the server
/// confirmed it. A failure shows even when the page that asked has closed:
/// nobody should believe that their data is gone.
Future<void> leaveTaste(
  BuildContext context,
  WidgetRef ref,
  String membershipId,
) async {
  final l10n = AppLocalizations.of(context);
  final app = Navigator.of(context, rootNavigator: true).context;
  final confirmed = await RelayDialog.confirm(
    context,
    title: l10n.tasteLeaveTitle,
    body: l10n.tasteLeaveBody,
    confirmLabel: l10n.tasteLeaveConfirm,
    cancelLabel: l10n.actionCancel,
    destructive: true,
  );
  if (!confirmed || !context.mounted) return;
  final result = await ref
      .read(tasteAccessProvider.notifier)
      .leave(membershipId);
  if (!app.mounted) return;
  if (result is! TasteDone) return showTasteFailure(app, result);
  // Flutter keeps drawn pictures for a while after the last use.
  PaintingBinding.instance.imageCache.clear();
  RelaySnackbar.show(app, message: l10n.tasteLeft);
  if (context.mounted) context.goNamed(TasteRoutes.hubName);
}

/// Opens the ordinary chat with this ID over the chat list, where it is from
/// now on: Back leads there and not to an introduction that is over.
void openMatchedChat(BuildContext context, String conversationId) {
  final router = GoRouter.of(context)..goNamed(AppRoutes.chatsName);
  unawaited(
    router.pushNamed(
      AppRoutes.conversationName,
      pathParameters: {AppRoutes.conversationIdParam: conversationId},
    ),
  );
}

/// Asks for a reason and has [send] report it. A failure shows even when the
/// page that asked has closed: nobody should believe that the person is
/// blocked.
Future<TasteResult?> reportIntroduction(
  BuildContext context,
  Future<TasteResult?> Function(TasteReportReason reason) send,
) async {
  final app = Navigator.of(context, rootNavigator: true).context;
  final reason = await _askReport(context);
  if (reason == null || !context.mounted) return null;
  final result = await send(reason);
  if (app.mounted) showTasteFailure(app, result);
  return result;
}

/// Asks for a reason and then for a confirmation; null when either is refused.
Future<TasteReportReason?> _askReport(BuildContext context) async {
  final l10n = AppLocalizations.of(context);
  final reason = await RelaySheet.show<TasteReportReason>(
    context,
    title: l10n.tasteReportTitle,
    child: Builder(
      builder: (context) => Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        mainAxisSize: MainAxisSize.min,
        children: [
          Text(l10n.tasteReportChoose),
          const SizedBox(height: RelaySpacing.sm),
          for (final reason in TasteReportReason.values)
            RelaySettingsRow(
              title: reasonLabel(l10n, reason),
              onTap: () => Navigator.of(context).pop(reason),
            ),
        ],
      ),
    ),
  );
  if (reason == null || !context.mounted) return null;
  final confirmed = await RelayDialog.confirm(
    context,
    title: l10n.tasteReportConfirm,
    body: l10n.tasteReportBody,
    confirmLabel: l10n.tasteReportAction,
    cancelLabel: l10n.actionCancel,
    destructive: true,
  );
  return confirmed ? reason : null;
}
