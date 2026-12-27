import 'package:material_ui/material_ui.dart';

import '../../../../core/l10n/app_localizations.dart';
import '../../../../core/ui/tokens/relay_semantic_colors.dart';
import '../../../../core/ui/tokens/relay_spacing.dart';
import '../../domain/taste_models.dart';
import 'taste_marks.dart';
import 'text_room.dart';

/// The way to the answers that an introduction needs (ADR-065), as a bar and
/// in words. Somebody who cannot be introduced now reads why.
class AnswerProgress extends StatelessWidget {
  const AnswerProgress(
    this.answered,
    this.membership, {
    super.key,
    this.finished = false,
  });

  final int answered;
  final TasteMembership membership;

  /// Whether no card is left to sort.
  final bool finished;

  /// Why nobody is introduced now, if that is so.
  String? _stopped(AppLocalizations l10n) => membership.paused
      ? l10n.tastePausedTitle
      : !membership.introductions
      ? l10n.tasteSwitchedOffTitle
      : null;

  String _hint(AppLocalizations l10n) =>
      _stopped(l10n) ??
      (answered < neededAnswers
          ? l10n.tasteProgressHint
          : finished
          ? l10n.tasteProgressFull
          : l10n.tasteProgressDone);

  /// The height it takes at [width].
  double heightAt(BuildContext context, double width) {
    final l10n = AppLocalizations.of(context);
    final text = Theme.of(context).textTheme;
    final short = l10n.tasteProgressShort(neededAnswers, neededAnswers);
    return textHeight(context, short, text.titleSmall, width) +
        RelaySpacing.xs +
        textHeight(context, _hint(l10n), text.bodySmall, width);
  }

  @override
  Widget build(BuildContext context) {
    final l10n = AppLocalizations.of(context);
    final theme = Theme.of(context);
    final colors = RelaySemanticColors.of(context);
    final step = answered.clamp(0, neededAnswers);
    final done = step == neededAnswers;
    final short = l10n.tasteProgressShort(step, neededAnswers);
    final stopped = _stopped(l10n);
    final hint = _hint(l10n);
    return Semantics(
      container: true,
      label: stopped != null || done
          ? '$short. $hint'
          : l10n.tasteProgress(step, neededAnswers),
      excludeSemantics: true,
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Row(
            children: [
              Expanded(
                child: TasteMeter(
                  value: step / neededAnswers,
                  fill: done ? colors.stepDone.fill : colors.stepNow.fill,
                  line: theme.colorScheme.outline,
                ),
              ),
              const SizedBox(width: RelaySpacing.md),
              Text(short, style: theme.textTheme.titleSmall),
            ],
          ),
          const SizedBox(height: RelaySpacing.xs),
          Text(
            hint,
            style: theme.textTheme.bodySmall?.copyWith(
              color: theme.colorScheme.onSurfaceVariant,
            ),
          ),
        ],
      ),
    );
  }
}
