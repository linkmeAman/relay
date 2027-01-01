import 'package:material_ui/material_ui.dart';

import '../../../../core/l10n/app_localizations.dart';
import '../../../../core/ui/components/relay_button.dart';
import '../../../../core/ui/motion/relay_enter.dart';
import '../../../../core/ui/tokens/relay_spacing.dart';
import '../../../../core/ui/tokens/relay_typography.dart';
import '../../domain/campfire_game.dart';
import '../../domain/campfire_puzzle.dart';
import '../campfire_texts.dart';
import 'campfire_picture.dart';
import 'campfire_week_dots.dart';

/// A solved puzzle: how long it took, with how many hints, and the week.
class CampfireSolvedView extends StatelessWidget {
  const CampfireSolvedView({
    super.key,
    required this.game,
    required this.today,
  });

  final CampfireGame game;

  /// The day the page was opened: a puzzle finished just after midnight still
  /// belongs to the week it was started in.
  final DateTime today;

  @override
  Widget build(BuildContext context) {
    final l10n = AppLocalizations.of(context);
    final theme = Theme.of(context);
    final scheme = theme.colorScheme;
    final muted = theme.textTheme.bodyLarge?.copyWith(
      color: scheme.onSurfaceVariant,
    );
    final name = campfirePuzzleName(context, game.puzzleId, today: today);
    final puzzle = CampfirePuzzle.parse(game.puzzleId);
    final isToday = puzzle is DailyCampfire && puzzle.isOn(today);
    return RelayEnter(
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          const CampfirePicture(),
          const SizedBox(height: RelaySpacing.lg),
          MergeSemantics(
            child: Semantics(
              liveRegion: true,
              header: true,
              child: Column(
                children: [
                  Text(
                    l10n.campfireSolved,
                    textAlign: TextAlign.center,
                    style: theme.textTheme.headlineMedium,
                  ),
                  Text(
                    campfireTime(game.seconds),
                    textAlign: TextAlign.center,
                    semanticsLabel: campfireTimeSpoken(l10n, game.seconds),
                    style: theme.textTheme.displaySmall?.copyWith(
                      color: scheme.primary,
                      fontFeatures: RelayTypography.tabular,
                    ),
                  ),
                  Text(
                    l10n.campfireHints(game.hints),
                    textAlign: TextAlign.center,
                    style: muted,
                  ),
                ],
              ),
            ),
          ),
          if (name != null)
            Text(
              l10n.campfireInfo(name, l10n.campfireCamps(game.size)),
              textAlign: TextAlign.center,
              style: theme.textTheme.bodyMedium?.copyWith(
                color: scheme.onSurfaceVariant,
              ),
            ),
          const SizedBox(height: RelaySpacing.xl),
          CampfireWeekDots(today),
          if (isToday) ...[
            const SizedBox(height: RelaySpacing.md),
            Text(
              l10n.campfireNightTomorrow,
              textAlign: TextAlign.center,
              style: theme.textTheme.bodyMedium?.copyWith(
                color: scheme.onSurfaceVariant,
              ),
            ),
          ],
        ],
      ),
    );
  }
}

/// The two ways on from a solved puzzle.
class CampfireSolvedActions extends StatelessWidget {
  const CampfireSolvedActions({
    super.key,
    required this.onShare,
    required this.onAnother,
    this.guest = false,
  });

  /// Null where nothing can be shared.
  final VoidCallback? onShare;
  final VoidCallback onAnother;
  final bool guest;

  @override
  Widget build(BuildContext context) {
    final l10n = AppLocalizations.of(context);
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        if (onShare case final onShare?) ...[
          RelayButton(
            label: guest ? l10n.guestSignInToShare : l10n.campfireShare,
            size: RelayButtonSize.large,
            onPressed: onShare,
          ),
          const SizedBox(height: RelaySpacing.md),
        ],
        RelayButton(
          label: l10n.campfireAnother,
          variant: RelayButtonVariant.outlined,
          onPressed: onAnother,
        ),
      ],
    );
  }
}
