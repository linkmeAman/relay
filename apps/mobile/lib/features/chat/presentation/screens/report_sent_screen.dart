import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';

import '../../../../app/router/routes.dart';
import '../../../../core/l10n/app_localizations.dart';
import '../../../../core/ui/components/relay_report_sent_page.dart';

/// "Report sent" after a report from a chat (ADR-072, `design/14` §3.7).
class ReportSentScreen extends StatelessWidget {
  const ReportSentScreen({super.key, required this.blocked, this.topBanner});

  /// What the server answered, not what the chat shows.
  final bool blocked;

  /// Sits under the app bar: the "credentials not saved" warning.
  final Widget? topBanner;

  @override
  Widget build(BuildContext context) {
    final l10n = AppLocalizations.of(context);
    return RelayReportSentPage(
      topBanner: topBanner,
      heading: l10n.tasteReportSentTitle,
      body: blocked ? l10n.chatReportBlocked : l10n.chatReportNotBlocked,
      lines: [
        (Icons.phone_rounded, l10n.tasteReportSentDanger),
        (Icons.schedule_rounded, l10n.tasteReportSentNext),
        if (blocked) (Icons.lock_open_rounded, l10n.tasteReportSentUnblock),
      ],
      actionLabel: l10n.chatReportBack,
      onAction: () => context.goNamed(AppRoutes.chatsName),
    );
  }
}
