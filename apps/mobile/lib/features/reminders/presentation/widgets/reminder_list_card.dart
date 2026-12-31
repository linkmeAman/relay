import 'package:material_ui/material_ui.dart';

import '../../../../core/l10n/app_localizations.dart';
import '../../../../core/ui/components/relay_button.dart';
import '../../../../core/ui/tokens/relay_layout.dart';
import '../../../../core/ui/tokens/relay_radius.dart';
import '../../../../core/ui/tokens/relay_semantic_colors.dart';
import '../../../../core/ui/tokens/relay_size.dart';
import '../../../../core/ui/tokens/relay_spacing.dart';
import '../../domain/reminder_models.dart';
import 'reminder_words.dart';

/// An open reminder in the list. A tap shows what can be done with it; one that
/// is due also has Done and Later.
class ReminderListCard extends StatelessWidget {
  const ReminderListCard({
    super.key,
    required this.reminder,
    required this.now,
    required this.busy,
    required this.fromAlert,
    required this.onOptions,
    required this.onDone,
    required this.onLater,
  });

  final Reminder reminder;
  final DateTime now;
  final bool busy;

  /// Whether its alert was tapped to come here.
  final bool fromAlert;
  final VoidCallback onOptions;
  final VoidCallback onDone;
  final VoidCallback onLater;

  @override
  Widget build(BuildContext context) {
    final scheme = Theme.of(context).colorScheme;
    final due = !reminder.dueAt.isAfter(now);
    final foreground = due ? scheme.onPrimaryContainer : scheme.onSurface;
    return Material(
      color: due ? scheme.primaryContainer : scheme.surfaceContainerLow,
      shape: RoundedRectangleBorder(
        borderRadius: BorderRadius.circular(RelayRadius.lg),
        side: fromAlert
            ? BorderSide(color: scheme.primary, width: 2)
            : BorderSide(
                color: due
                    ? scheme.primaryContainer
                    : RelaySemanticColors.of(context).cardBorder,
              ),
      ),
      clipBehavior: Clip.antiAlias,
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        mainAxisSize: MainAxisSize.min,
        children: [
          MergeSemantics(
            child: Semantics(
              button: true,
              selected: fromAlert ? true : null,
              hint: AppLocalizations.of(context).remindersOptionsHint,
              child: InkWell(
                onTap: busy ? null : onOptions,
                child: Padding(
                  padding: const EdgeInsets.all(RelaySpacing.lg),
                  child: _Words(
                    reminder: reminder,
                    now: now,
                    fromAlert: fromAlert,
                    foreground: foreground,
                    quiet: due ? foreground : scheme.onSurfaceVariant,
                  ),
                ),
              ),
            ),
          ),
          if (due)
            Padding(
              padding: const EdgeInsets.only(
                left: RelaySpacing.lg,
                right: RelaySpacing.lg,
                bottom: RelaySpacing.lg,
              ),
              child: _DueButtons(
                color: foreground,
                onDone: busy ? null : onDone,
                onLater: busy ? null : onLater,
              ),
            ),
        ],
      ),
    );
  }
}

class _Words extends StatelessWidget {
  const _Words({
    required this.reminder,
    required this.now,
    required this.fromAlert,
    required this.foreground,
    required this.quiet,
  });

  final Reminder reminder;
  final DateTime now;
  final bool fromAlert;
  final Color foreground;
  final Color quiet;

  @override
  Widget build(BuildContext context) {
    final l10n = AppLocalizations.of(context);
    final texts = Theme.of(context).textTheme;
    final peer = reminder.shared ? reminder.peerHandle : null;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      mainAxisSize: MainAxisSize.min,
      children: [
        if (fromAlert) ...[
          _IconLine(
            icon: Icons.notifications_active_outlined,
            text: l10n.remindersFromAlert,
            color: foreground,
          ),
          const SizedBox(height: RelaySpacing.sm),
        ],
        Row(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            Expanded(
              child: Text(
                reminder.text,
                style: texts.titleMedium?.copyWith(color: foreground),
              ),
            ),
            const SizedBox(width: RelaySpacing.sm),
            Icon(Icons.more_horiz_rounded, size: RelaySize.icon, color: quiet),
          ],
        ),
        const SizedBox(height: RelaySpacing.xs),
        Text(
          reminderWhen(context, reminder.dueAt, now),
          style: texts.bodyMedium?.copyWith(color: quiet),
        ),
        const SizedBox(height: RelaySpacing.sm),
        _IconLine(
          icon: reminder.shared
              ? Icons.people_outline_rounded
              : Icons.person_outline_rounded,
          text: reminder.shared
              ? peer == null
                    ? l10n.remindersBothOfUs
                    : l10n.remindersWithPerson(reminderPerson(context, peer))
              : l10n.remindersOnlyYou,
          color: quiet,
        ),
      ],
    );
  }
}

class _IconLine extends StatelessWidget {
  const _IconLine({
    required this.icon,
    required this.text,
    required this.color,
  });

  final IconData icon;
  final String text;
  final Color color;

  @override
  Widget build(BuildContext context) => Row(
    children: [
      Icon(icon, size: RelaySize.iconDense, color: color),
      const SizedBox(width: RelaySpacing.sm),
      Expanded(
        child: Text(
          text,
          style: Theme.of(context).textTheme.bodyMedium?.copyWith(color: color),
        ),
      ),
    ],
  );
}

class _DueButtons extends StatelessWidget {
  const _DueButtons({
    required this.color,
    required this.onDone,
    required this.onLater,
  });

  /// For the outlined button, which stands on the card and not on the page.
  final Color color;
  final VoidCallback? onDone;
  final VoidCallback? onLater;

  @override
  Widget build(BuildContext context) {
    final l10n = AppLocalizations.of(context);
    final done = RelayButton(
      label: l10n.remindersActionDone,
      icon: Icons.check_rounded,
      expand: true,
      onPressed: onDone,
    );
    final later = OutlinedButtonTheme(
      data: OutlinedButtonThemeData(
        style: OutlinedButton.styleFrom(
          foregroundColor: color,
          side: BorderSide(color: color),
        ).merge(OutlinedButtonTheme.of(context).style),
      ),
      child: RelayButton(
        label: l10n.remindersActionLater,
        icon: Icons.schedule_rounded,
        variant: RelayButtonVariant.outlined,
        expand: true,
        onPressed: onLater,
      ),
    );
    if (MediaQuery.textScalerOf(context).scale(1) >=
        RelayLayout.stackTextScale) {
      return Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        mainAxisSize: MainAxisSize.min,
        children: [
          done,
          const SizedBox(height: RelaySpacing.sm),
          later,
        ],
      );
    }
    return Row(
      children: [
        Expanded(child: done),
        const SizedBox(width: RelaySpacing.sm),
        Expanded(child: later),
      ],
    );
  }
}
