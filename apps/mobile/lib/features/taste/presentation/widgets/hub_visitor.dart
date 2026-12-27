import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:material_ui/material_ui.dart';

import '../../../../core/l10n/app_localizations.dart';
import '../../../../core/ui/brand/relay_illustration.dart';
import '../../../../core/ui/components/relay_button.dart';
import '../../../../core/ui/components/relay_hero.dart';
import '../../../../core/ui/components/relay_section.dart';
import '../../../../core/ui/components/relay_snackbar.dart';
import '../../../../core/ui/tokens/relay_layout.dart';
import '../../../../core/ui/tokens/relay_semantic_colors.dart';
import '../../../../core/ui/tokens/relay_size.dart';
import '../../../../core/ui/tokens/relay_spacing.dart';
import '../../application/taste_access_controller.dart';
import '../../application/taste_result.dart';
import '../../domain/taste_models.dart';
import 'equal_buttons.dart';
import 'report_sheet.dart';
import 'taste_actions.dart';
import 'taste_marks.dart';

/// What Memes is, for somebody who has not joined. The button is at the bottom
/// of the page.
class HubNewcomer extends StatelessWidget {
  const HubNewcomer({super.key});

  @override
  Widget build(BuildContext context) {
    final l10n = AppLocalizations.of(context);
    final text = Theme.of(context).textTheme;
    final colors = RelaySemanticColors.of(context).areaMemes;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        RelayHero(
          colors: colors,
          child: Column(
            children: [
              const RelayIllustration(
                kind: RelayIllustrationKind.memeCards,
                size: RelaySize.illustrationCompact,
              ),
              const SizedBox(height: RelaySpacing.sm),
              Semantics(
                header: true,
                child: Text(
                  l10n.tasteHeadline,
                  textAlign: TextAlign.center,
                  style: text.headlineMedium?.copyWith(color: colors.on),
                ),
              ),
            ],
          ),
        ),
        const SizedBox(height: RelaySpacing.lg),
        RelaySection(
          children: [
            for (final (i, (title, help)) in [
              (l10n.tasteHowOne, l10n.tasteHowOneHelp),
              (l10n.tasteHowTwo, l10n.tasteHowTwoHelp),
              (l10n.tasteHowThree, l10n.tasteHowThreeHelp),
            ].indexed)
              _HowRow(number: i + 1, title: title, help: help),
          ],
        ),
      ],
    );
  }
}

class _HowRow extends StatelessWidget {
  const _HowRow({
    required this.number,
    required this.title,
    required this.help,
  });

  final int number;
  final String title;
  final String help;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    return MergeSemantics(
      child: Padding(
        padding: const EdgeInsets.symmetric(
          horizontal: RelaySpacing.lg,
          vertical: RelaySpacing.md,
        ),
        child: Row(
          children: [
            TasteTile.number(number),
            const SizedBox(width: RelaySpacing.lg),
            Expanded(
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  Text(title, style: theme.textTheme.titleMedium),
                  Text(
                    help,
                    style: theme.textTheme.bodyMedium?.copyWith(
                      color: theme.colorScheme.onSurfaceVariant,
                    ),
                  ),
                ],
              ),
            ),
          ],
        ),
      ),
    );
  }
}

/// The area is closed to this person. What they left in it they can still
/// delete, and an open introduction report; nothing else (ADR-069).
class HubUnavailable extends ConsumerWidget {
  const HubUnavailable(this.access, {super.key, required this.changing});

  final TasteUnavailable access;
  final bool changing;

  Future<void> _report(
    BuildContext context,
    WidgetRef ref,
    String introductionId,
  ) async {
    final app = Navigator.of(context, rootNavigator: true).context;
    final result = await reportIntroduction(
      context,
      (reason) =>
          ref.read(tasteAccessProvider.notifier).report(introductionId, reason),
    );
    if (result is TasteDone && app.mounted) {
      RelaySnackbar.show(
        app,
        message: AppLocalizations.of(app).tasteReportDone,
      );
    }
  }

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final l10n = AppLocalizations.of(context);
    final TasteUnavailable(:leaveId, :introductionId, :retry) = access;
    Widget offer(String text, String label, VoidCallback onPressed) => Padding(
      padding: const EdgeInsets.all(RelaySpacing.lg),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Text(text, style: Theme.of(context).textTheme.bodyLarge),
          const SizedBox(height: RelaySpacing.md),
          RelayButton(
            label: label,
            variant: RelayButtonVariant.outlined,
            expand: true,
            onPressed: changing ? null : onPressed,
          ),
        ],
      ),
    );
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        HubNotice(l10n.tasteUnavailable, art: RelayIllustrationKind.offline),
        if (retry) ...[
          const SizedBox(height: RelaySpacing.lg),
          RelayButton(
            label: l10n.actionRetry,
            size: RelayButtonSize.large,
            expand: true,
            onPressed: changing
                ? null
                : () => ref.read(tasteAccessProvider.notifier).refresh(),
          ),
        ],
        if (introductionId != null || leaveId != null) ...[
          const SizedBox(height: RelaySpacing.xl),
          RelaySection(
            children: [
              if (introductionId != null)
                offer(
                  l10n.tasteUnavailableIntroduction,
                  l10n.tasteReport,
                  () => _report(context, ref, introductionId),
                ),
              if (leaveId != null)
                offer(
                  l10n.tasteUnavailableData,
                  l10n.tasteLeave,
                  () => leaveTaste(context, ref, leaveId),
                ),
            ],
          ),
        ],
      ],
    );
  }
}

/// Says why there is nothing here, with a drawing where there is room for it.
class HubNotice extends StatelessWidget {
  const HubNotice(this.text, {super.key, required this.art});

  final String text;
  final RelayIllustrationKind art;

  @override
  Widget build(BuildContext context) => Semantics(
    container: true,
    liveRegion: true,
    child: Column(
      children: [
        if (!isLargeText(context) &&
            MediaQuery.sizeOf(context).height >= RelayLayout.compactHeight) ...[
          RelayIllustration(kind: art),
          const SizedBox(height: RelaySpacing.lg),
        ],
        Text(
          text,
          textAlign: TextAlign.center,
          style: Theme.of(context).textTheme.titleMedium,
        ),
      ],
    ),
  );
}
