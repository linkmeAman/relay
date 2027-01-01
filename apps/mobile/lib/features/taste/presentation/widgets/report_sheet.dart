import 'package:material_ui/material_ui.dart';

import '../../../../core/l10n/app_localizations.dart';
import '../../../../core/ui/components/relay_dialog.dart';
import '../../../../core/ui/components/relay_report_sheet.dart';
import '../../application/taste_result.dart';
import '../../domain/taste_models.dart';
import 'taste_actions.dart';
import 'taste_labels.dart';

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
  final reason = await RelayReportSheet.show<TasteReportReason>(
    Navigator.of(context, rootNavigator: true).context,
    title: l10n.tasteReportTitle,
    intro: l10n.tasteReportChoose,
    reasons: [
      for (final reason in TasteReportReason.values)
        RelayReportReason(reason, reasonLabel(l10n, reason)),
    ],
    nextLabel: l10n.tasteContinue,
    cancelLabel: l10n.actionCancel,
  );
  if (reason == null || !context.mounted) return null;
  final confirmed = await RelayDialog.confirm(
    context,
    title: l10n.tasteReportConfirm,
    body:
        '${l10n.tasteReportReason(reasonLabel(l10n, reason))}\n\n'
        '${l10n.tasteReportBody}',
    confirmLabel: l10n.tasteReportAction,
    cancelLabel: l10n.actionCancel,
    destructive: true,
  );
  return confirmed ? reason : null;
}
