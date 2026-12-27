import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';

import '../../../../core/l10n/app_localizations.dart';
import '../../../../core/ui/components/relay_button.dart';
import '../../../../core/ui/components/relay_scaffold.dart';
import '../../../../core/ui/components/relay_section.dart';
import '../../../../core/ui/tokens/relay_semantic_colors.dart';
import '../../../../core/ui/tokens/relay_size.dart';
import '../../../../core/ui/tokens/relay_spacing.dart';
import '../taste_routes.dart';

/// After a report: what happened, what comes next and how to undo the block.
class ReportSentPage extends StatelessWidget {
  const ReportSentPage({super.key, required this.topBanner});

  final Widget? topBanner;

  @override
  Widget build(BuildContext context) {
    final l10n = AppLocalizations.of(context);
    final theme = Theme.of(context);
    final colour = theme.colorScheme.onSurfaceVariant;
    final done = RelaySemanticColors.of(context).stepDone;
    return RelayScaffold(
      title: l10n.tasteIntroduction,
      topBanner: topBanner,
      bottomBar: RelayButton(
        label: l10n.tasteBackToMemes,
        size: RelayButtonSize.large,
        expand: true,
        onPressed: () => context.goNamed(TasteRoutes.hubName),
      ),
      child: Column(
        children: [
          const SizedBox(height: RelaySpacing.xl),
          CircleAvatar(
            radius: RelaySize.touch,
            backgroundColor: done.fill,
            child: Icon(
              Icons.check_rounded,
              size: RelaySize.touch,
              color: done.on,
            ),
          ),
          const SizedBox(height: RelaySpacing.lg),
          Semantics(
            header: true,
            child: Text(
              l10n.tasteReportSentTitle,
              textAlign: TextAlign.center,
              style: theme.textTheme.headlineMedium,
            ),
          ),
          const SizedBox(height: RelaySpacing.sm),
          Text(
            l10n.tasteReportSentBody,
            textAlign: TextAlign.center,
            style: theme.textTheme.bodyLarge?.copyWith(color: colour),
          ),
          const SizedBox(height: RelaySpacing.xl),
          RelaySection(
            children: [
              _Line(Icons.schedule_rounded, l10n.tasteReportSentNext),
              _Line(Icons.lock_open_rounded, l10n.tasteReportSentUnblock),
              _Line(Icons.phone_rounded, l10n.tasteReportSentDanger),
            ],
          ),
        ],
      ),
    );
  }
}

class _Line extends StatelessWidget {
  const _Line(this.icon, this.text);

  final IconData icon;
  final String text;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    return Padding(
      padding: const EdgeInsets.all(RelaySpacing.lg),
      child: Row(
        children: [
          Icon(icon, color: theme.colorScheme.onSurfaceVariant),
          const SizedBox(width: RelaySpacing.md),
          Expanded(child: Text(text, style: theme.textTheme.bodyLarge)),
        ],
      ),
    );
  }
}
