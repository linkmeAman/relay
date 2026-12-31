import 'package:material_ui/material_ui.dart';

import '../../../../core/l10n/app_localizations.dart';
import '../../../../core/ui/components/relay_section.dart';
import '../../../../core/ui/components/relay_settings_row.dart';
import '../../../../core/ui/tokens/relay_spacing.dart';
import '../../domain/reminder_models.dart';
import '../../domain/reminder_sections.dart';
import 'reminder_list_card.dart';
import 'reminder_words.dart';

/// Now, Coming up and the folded Done part of the list.
class ReminderSectionsView extends StatelessWidget {
  const ReminderSectionsView({
    super.key,
    required this.sections,
    required this.now,
    required this.busy,
    required this.doneOpen,
    required this.markedId,
    required this.markedKey,
    required this.onDoneOpen,
    required this.onOptions,
    required this.onDone,
    required this.onLater,
  });

  final ReminderSections sections;
  final DateTime now;

  /// The ids that are being changed.
  final Set<String> busy;
  final bool doneOpen;

  /// The reminder whose alert was tapped; [markedKey] finds it on the page.
  final String? markedId;
  final GlobalKey markedKey;
  final ValueChanged<bool> onDoneOpen;
  final ValueChanged<Reminder> onOptions;
  final ValueChanged<Reminder> onDone;
  final ValueChanged<Reminder> onLater;

  List<Widget> _open(String title, List<Reminder> reminders) => [
    if (reminders.isNotEmpty) ReminderHeading(title),
    for (final each in reminders)
      Padding(
        key: each.id == markedId ? markedKey : ValueKey(each.id),
        padding: const EdgeInsets.only(bottom: RelaySpacing.md),
        child: ReminderListCard(
          reminder: each,
          now: now,
          busy: busy.contains(each.id),
          fromAlert: each.id == markedId,
          onOptions: () => onOptions(each),
          onDone: () => onDone(each),
          onLater: () => onLater(each),
        ),
      ),
    if (reminders.isNotEmpty) const SizedBox(height: RelaySpacing.md),
  ];

  @override
  Widget build(BuildContext context) {
    final l10n = AppLocalizations.of(context);
    final done = sections.done;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      mainAxisSize: MainAxisSize.min,
      children: [
        ..._open(l10n.remindersNowHeader, sections.now),
        ..._open(l10n.remindersComingUpHeader, sections.comingUp),
        if (done.isNotEmpty) ...[
          ReminderHeading(l10n.remindersDoneHeader),
          RelaySection(
            children: [
              Semantics(
                expanded: doneOpen,
                child: RelaySettingsRow(
                  icon: Icons.check_rounded,
                  title: l10n.remindersDoneCount(done.length),
                  trailing: Icon(
                    doneOpen
                        ? Icons.expand_less_rounded
                        : Icons.expand_more_rounded,
                    color: Theme.of(context).colorScheme.onSurfaceVariant,
                  ),
                  onTap: () => onDoneOpen(!doneOpen),
                ),
              ),
              if (doneOpen)
                for (final each in done)
                  RelaySettingsRow(
                    key: each.id == markedId ? markedKey : ValueKey(each.id),
                    title: each.text,
                    subtitle: l10n.remindersDoneAt(
                      // [now] is the start of the minute: what was done just
                      // now is never still to come.
                      reminderWhen(
                        context,
                        each.doneAt!,
                        each.doneAt!.isAfter(now) ? each.doneAt! : now,
                      ),
                    ),
                    onTap: busy.contains(each.id)
                        ? null
                        : () => onOptions(each),
                  ),
            ],
          ),
          const SizedBox(height: RelaySpacing.lg),
        ],
      ],
    );
  }
}

class ReminderHeading extends StatelessWidget {
  const ReminderHeading(this.text, {super.key});

  final String text;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    return Padding(
      padding: const EdgeInsets.only(
        left: RelaySpacing.xs,
        right: RelaySpacing.xs,
        bottom: RelaySpacing.sm,
      ),
      child: Semantics(
        header: true,
        child: Text(
          text,
          style: theme.textTheme.titleSmall?.copyWith(
            color: theme.colorScheme.onSurfaceVariant,
          ),
        ),
      ),
    );
  }
}
