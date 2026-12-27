import 'package:material_ui/material_ui.dart';

import '../../../../core/l10n/app_localizations.dart';
import '../../../../core/ui/components/relay_button.dart';
import '../../../../core/ui/components/relay_choice.dart';
import '../../../../core/ui/components/relay_dialog.dart';
import '../../../../core/ui/components/relay_sheet.dart';
import '../../../../core/ui/motion/relay_motion.dart';
import '../../../../core/ui/tokens/relay_spacing.dart';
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
  final reason = await RelaySheet.show<TasteReportReason>(
    context,
    title: l10n.tasteReportTitle,
    child: const _Reasons(),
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

/// The reasons. A tap only marks one, so that everybody sees what they chose
/// before they go on.
class _Reasons extends StatefulWidget {
  const _Reasons();

  @override
  State<_Reasons> createState() => _ReasonsState();
}

class _ReasonsState extends State<_Reasons> {
  final GlobalKey _next = GlobalKey();
  TasteReportReason? _reason;

  void _choose(TasteReportReason reason) {
    setState(() => _reason = reason);
    // On a small phone the way on is below the edge.
    WidgetsBinding.instance.addPostFrameCallback((_) {
      final next = _next.currentContext;
      if (next == null || !next.mounted) return;
      Scrollable.ensureVisible(
        next,
        alignmentPolicy: ScrollPositionAlignmentPolicy.keepVisibleAtEnd,
        duration: RelayMotion.of(next, RelayMotion.short),
      );
    });
  }

  @override
  Widget build(BuildContext context) {
    final l10n = AppLocalizations.of(context);
    final theme = Theme.of(context);
    final reason = _reason;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      mainAxisSize: MainAxisSize.min,
      children: [
        Text(
          l10n.tasteReportChoose,
          style: theme.textTheme.bodyLarge?.copyWith(
            color: theme.colorScheme.onSurfaceVariant,
          ),
        ),
        const SizedBox(height: RelaySpacing.lg),
        for (final each in TasteReportReason.values) ...[
          RelayChoiceRow(
            label: reasonLabel(l10n, each),
            selected: each == reason,
            onTap: () => _choose(each),
          ),
          const SizedBox(height: RelaySpacing.sm),
        ],
        const SizedBox(height: RelaySpacing.sm),
        RelayButton(
          key: _next,
          label: l10n.tasteContinue,
          size: RelayButtonSize.large,
          expand: true,
          onPressed: reason == null
              ? null
              : () => Navigator.of(context).pop(reason),
        ),
        const SizedBox(height: RelaySpacing.xs),
        RelayButton(
          label: l10n.actionCancel,
          variant: RelayButtonVariant.text,
          expand: true,
          onPressed: () => Navigator.of(context).pop(),
        ),
      ],
    );
  }
}
