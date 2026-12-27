import 'dart:async';

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';

import '../../../../app/router/routes.dart';
import '../../../../core/l10n/app_localizations.dart';
import '../../../../core/ui/components/relay_banner.dart';
import '../../../../core/ui/components/relay_button.dart';
import '../../../../core/ui/components/relay_report_sheet.dart';
import '../../../../core/ui/components/relay_settings_row.dart';
import '../../../../core/ui/components/relay_sheet.dart';
import '../../../../core/ui/components/relay_snackbar.dart';
import '../../../../core/ui/feedback/relay_haptics.dart';
import '../../../../core/ui/tokens/relay_size.dart';
import '../../../../core/ui/tokens/relay_spacing.dart';
import '../../application/chat_reporter.dart';
import '../../domain/chat_report.dart';

/// Reports the person in a chat (ADR-072): a reason, then what a report does
/// and the button that sends it, then the page "Report sent". Closing any step
/// before that button sends nothing.
Future<void> reportPerson(
  BuildContext context,
  WidgetRef ref,
  String conversationId,
) async {
  // A second quick tap must not open the reasons twice.
  if (!(ModalRoute.of(context)?.isCurrent ?? true)) return;
  final l10n = AppLocalizations.of(context);
  final reporter = ref.read(chatReporterProvider);
  final reason = await RelayReportSheet.show<ChatReportReason>(
    context,
    title: l10n.tasteReportTitle,
    intro: l10n.tasteReportChoose,
    reasons: [
      for (final reason in ChatReportReason.values)
        RelayReportReason(reason, _reasonLabel(l10n, reason)),
    ],
    nextLabel: l10n.tasteContinue,
    cancelLabel: l10n.actionCancel,
  );
  if (reason == null || !context.mounted) return;
  final sent = await RelaySheet.show<ChatReportSent>(
    context,
    title: l10n.tasteReportConfirm,
    draggable: false,
    child: _Explanation(
      reporter: reporter,
      conversationId: conversationId,
      reason: reason,
    ),
  );
  if (sent == null || !context.mounted) return;
  unawaited(
    context.pushNamed<void>(
      AppRoutes.reportSentName,
      pathParameters: {AppRoutes.conversationIdParam: conversationId},
      extra: sent.blocked,
    ),
  );
}

String _reasonLabel(AppLocalizations l10n, ChatReportReason reason) =>
    switch (reason) {
      ChatReportReason.spam => l10n.tasteReasonSpam,
      ChatReportReason.harassment => l10n.tasteReasonHarassment,
      ChatReportReason.underage => l10n.tasteReasonUnderage,
      ChatReportReason.sexual => l10n.tasteReasonSexual,
      ChatReportReason.threat => l10n.tasteReasonThreat,
      ChatReportReason.other => l10n.tasteReasonOther,
    };

/// The general error texts speak of other things, like a username nobody has
/// (UID-041).
String _problemText(AppLocalizations l10n, ChatReportProblem problem) =>
    switch (problem) {
      ChatReportProblem.unclear => l10n.chatReportUnclear,
      ChatReportProblem.tooMany => l10n.chatReportTooMany,
      ChatReportProblem.chatGone => l10n.chatReportChatGone,
      ChatReportProblem.sessionEnded => l10n.errorSessionEnded,
      ChatReportProblem.refused => l10n.chatReportRefused,
    };

/// The row in the chat options and in Chat info, there only when the server
/// lets the caller report.
class ReportPersonRow extends StatelessWidget {
  const ReportPersonRow({super.key, required this.onTap});

  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) {
    final l10n = AppLocalizations.of(context);
    return RelaySettingsRow(
      title: l10n.tasteReport,
      subtitle: l10n.chatReportHelp,
      icon: Icons.flag_rounded,
      destructive: true,
      onTap: onTap,
    );
  }
}

/// What a report does, and the button that sends it. It gives back only an
/// answer of the server. After a failure the reason stays and one can try
/// again, unless the server no longer knows the chat.
class _Explanation extends StatefulWidget {
  const _Explanation({
    required this.reporter,
    required this.conversationId,
    required this.reason,
  });

  final ChatReporter reporter;
  final String conversationId;
  final ChatReportReason reason;

  @override
  State<_Explanation> createState() => _ExplanationState();
}

class _ExplanationState extends State<_Explanation> {
  final GlobalKey _banner = GlobalKey();
  bool _sending = false;
  ChatReportProblem? _problem;

  Future<void> _send() async {
    if (_sending) return;
    final l10n = AppLocalizations.of(context);
    final app = Navigator.of(context, rootNavigator: true).context;
    final container = ProviderScope.containerOf(context, listen: false);
    setState(() {
      _sending = true;
      _problem = null;
    });
    final result = await widget.reporter.report(
      widget.conversationId,
      widget.reason,
    );
    // Nothing of an account that has ended is shown.
    if (!app.mounted ||
        !identical(container.read(chatReporterProvider), widget.reporter)) {
      if (mounted) setState(() => _sending = false);
      return;
    }
    if (result is ChatReportNotConfirmed) RelayHaptics.error();
    if (!mounted) {
      // The chat has gone meanwhile, but its report still has an end.
      RelaySnackbar.show(
        app,
        message: switch (result) {
          ChatReportSent() => l10n.tasteReportSentTitle,
          ChatReportNotConfirmed(:final problem) => _problemText(l10n, problem),
        },
      );
      return;
    }
    switch (result) {
      case ChatReportSent():
        Navigator.of(context).pop(result);
      case ChatReportNotConfirmed(:final problem):
        setState(() {
          _sending = false;
          _problem = problem;
        });
        // With large text it is below the edge.
        WidgetsBinding.instance.addPostFrameCallback(
          (_) => _banner.currentContext?.findRenderObject()?.showOnScreen(),
        );
    }
  }

  @override
  Widget build(BuildContext context) {
    final l10n = AppLocalizations.of(context);
    final theme = Theme.of(context);
    final problem = _problem;
    final gone = problem == ChatReportProblem.chatGone;
    return PopScope(
      canPop: !_sending,
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        mainAxisSize: MainAxisSize.min,
        children: [
          Text(
            l10n.tasteReportReason(_reasonLabel(l10n, widget.reason)),
            style: theme.textTheme.titleMedium,
          ),
          const SizedBox(height: RelaySpacing.md),
          Text(l10n.chatReportExplain, style: theme.textTheme.bodyLarge),
          const SizedBox(height: RelaySpacing.lg),
          Row(
            children: [
              Icon(
                Icons.phone_rounded,
                size: RelaySize.icon,
                color: theme.colorScheme.onSurfaceVariant,
              ),
              const SizedBox(width: RelaySpacing.md),
              Expanded(
                child: Text(
                  l10n.tasteReportSentDanger,
                  style: theme.textTheme.bodyLarge,
                ),
              ),
            ],
          ),
          const SizedBox(height: RelaySpacing.xl),
          if (problem != null) ...[
            RelayBanner(
              key: _banner,
              message: _problemText(l10n, problem),
              kind: RelayBannerKind.error,
            ),
            const SizedBox(height: RelaySpacing.lg),
          ],
          if (!gone) ...[
            RelayButton(
              label: problem == null
                  ? l10n.tasteReportAction
                  : l10n.actionTryAgain,
              icon: Icons.flag_rounded,
              variant: RelayButtonVariant.destructive,
              size: RelayButtonSize.large,
              expand: true,
              loading: _sending,
              onPressed: _send,
            ),
            const SizedBox(height: RelaySpacing.xs),
          ],
          RelayButton(
            label: gone ? l10n.actionClose : l10n.actionCancel,
            variant: RelayButtonVariant.text,
            expand: true,
            onPressed: _sending ? null : () => Navigator.of(context).pop(),
          ),
        ],
      ),
    );
  }
}
