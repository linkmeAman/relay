import 'package:material_ui/material_ui.dart';

import '../../../../core/l10n/app_localizations.dart';
import '../../../../core/ui/components/relay_button.dart';
import '../../../../core/ui/tokens/relay_radius.dart';
import '../../../../core/ui/tokens/relay_size.dart';
import '../../../../core/ui/tokens/relay_spacing.dart';
import '../../../../core/ui/tokens/relay_typography.dart';
import '../../domain/campfire_game.dart';
import '../campfire_texts.dart';
import 'camp_square.dart';

/// A solved puzzle in a chat, in place of the text of its message. The chat
/// decides where it stands and how wide it is.
///
/// Until the person has solved the puzzle too, the time of the other one is
/// nowhere on it, also not for a screen reader.
class CampfireCard extends StatelessWidget {
  const CampfireCard({
    super.key,
    required this.puzzleId,
    required this.sender,
    required this.seconds,
    required this.hints,
    required this.mine,
    required this.onPlay,
  });

  final String puzzleId;

  /// The other person as the chat shows them; null on your own card.
  final String? sender;

  /// What the card says about the sender.
  final int seconds;
  final int hints;

  /// Your own game of this puzzle; one that is not solved counts as none.
  final CampfireGame? mine;
  final VoidCallback onPlay;

  @override
  Widget build(BuildContext context) {
    final l10n = AppLocalizations.of(context);
    final theme = Theme.of(context);
    final scheme = theme.colorScheme;
    final on = scheme.onPrimaryContainer;
    final body = theme.textTheme.bodyMedium?.copyWith(color: on);
    final sender = this.sender;
    final mine = switch (this.mine) {
      final CampfireGame game when game.isSolved => game,
      _ => null,
    };
    final name = campfirePuzzleName(context, puzzleId);
    return Container(
      padding: const EdgeInsets.all(RelaySpacing.lg),
      decoration: BoxDecoration(
        color: scheme.primaryContainer,
        borderRadius: BorderRadius.circular(RelayRadius.bubble),
      ),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        mainAxisSize: MainAxisSize.min,
        children: [
          MergeSemantics(
            child: Row(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Container(
                  width: RelayAvatarSize.md,
                  height: RelayAvatarSize.md,
                  decoration: BoxDecoration(
                    shape: BoxShape.circle,
                    color: scheme.surface,
                  ),
                  child: Icon(
                    campfireIcon,
                    size: RelaySize.icon,
                    color: scheme.primary,
                  ),
                ),
                const SizedBox(width: RelaySpacing.md),
                Expanded(
                  child: Column(
                    crossAxisAlignment: CrossAxisAlignment.start,
                    children: [
                      Text(
                        name == null
                            ? l10n.campfireTitle
                            : l10n.campfireCardTitle(name),
                        style: theme.textTheme.titleMedium?.copyWith(color: on),
                      ),
                      const SizedBox(height: RelaySpacing.xs),
                      if (sender == null) ...[
                        Text(
                          l10n.campfireCardMine(campfireTime(seconds)),
                          semanticsLabel: l10n.campfireCardMine(
                            campfireTimeSpoken(l10n, seconds),
                          ),
                          style: body,
                        ),
                        Text(l10n.campfireHints(hints), style: body),
                      ] else if (mine == null)
                        Text(l10n.campfireCardTheirs(sender), style: body)
                      else
                        Text(l10n.campfireCardBoth, style: body),
                    ],
                  ),
                ),
              ],
            ),
          ),
          if (sender != null) ...[
            const SizedBox(height: RelaySpacing.md),
            if (mine == null)
              RelayButton(label: l10n.campfireCardPlay, onPressed: onPlay)
            else ...[
              _Result(l10n.campfireCardYou, mine.seconds, mine.hints),
              const SizedBox(height: RelaySpacing.sm),
              _Result(sender, seconds, hints),
            ],
          ],
        ],
      ),
    );
  }
}

/// One person's time. Large text or a long name puts it on a line of its own.
class _Result extends StatelessWidget {
  const _Result(this.name, this.seconds, this.hints);

  final String name;
  final int seconds;
  final int hints;

  @override
  Widget build(BuildContext context) {
    final l10n = AppLocalizations.of(context);
    final theme = Theme.of(context);
    final on = theme.colorScheme.onPrimaryContainer;
    final used = l10n.campfireHints(hints);
    return MergeSemantics(
      child: Wrap(
        alignment: WrapAlignment.spaceBetween,
        spacing: RelaySpacing.md,
        children: [
          Text(name, style: theme.textTheme.bodyMedium?.copyWith(color: on)),
          Text(
            l10n.campfireCardResult(campfireTime(seconds), used),
            semanticsLabel: l10n.campfireCardResult(
              campfireTimeSpoken(l10n, seconds),
              used,
            ),
            style: theme.textTheme.titleSmall?.copyWith(
              color: on,
              fontFeatures: RelayTypography.tabular,
            ),
          ),
        ],
      ),
    );
  }
}
