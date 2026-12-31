import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:material_ui/material_ui.dart';

import '../../../../core/l10n/app_localizations.dart';
import '../../../../core/ui/tokens/relay_radius.dart';
import '../../../../core/ui/tokens/relay_size.dart';
import '../../../../core/ui/tokens/relay_spacing.dart';
import '../../application/reminders_providers.dart';
import '../../domain/reminder_models.dart';
import '../../domain/reminder_sections.dart';
import '../../domain/reminder_text.dart';
import '../../domain/reminder_times.dart';
import 'reminder_now_on_resume.dart';
import 'reminder_words.dart';

/// The way to the reminders on the Chats page: what is due, or what comes next.
/// It fills the place it gets, so that it is as tall as the tile beside it.
class RemindersTile extends ConsumerWidget {
  const RemindersTile({super.key, required this.onTap});

  final VoidCallback onTap;

  /// Longer texts are cut at a word, so that the time stays in sight.
  static const int _textLimit = 32;

  @override
  Widget build(BuildContext context, WidgetRef ref) =>
      ReminderNowOnResume(child: _tile(context, ref));

  Widget _tile(BuildContext context, WidgetRef ref) {
    final l10n = AppLocalizations.of(context);
    final theme = Theme.of(context);
    final scheme = theme.colorScheme;
    final list = ref.watch(remindersProvider);
    final now = ref.watch(reminderNowProvider);
    final reminders = list.value;
    final line = reminders != null
        ? _line(context, ReminderSections.of(reminders, now), now)
        : list.hasError
        ? l10n.remindersTileError
        : l10n.remindersLoading;
    return MergeSemantics(
      child: Semantics(
        button: true,
        child: Material(
          color: scheme.secondaryContainer,
          borderRadius: BorderRadius.circular(RelayRadius.lg),
          clipBehavior: Clip.antiAlias,
          child: InkWell(
            onTap: onTap,
            child: Padding(
              padding: const EdgeInsets.all(RelaySpacing.lg),
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.start,
                mainAxisSize: MainAxisSize.min,
                children: [
                  Row(
                    children: [
                      Icon(
                        Icons.notifications_none_rounded,
                        size: RelaySize.icon,
                        color: scheme.onSecondaryContainer,
                      ),
                      const SizedBox(width: RelaySpacing.sm),
                      Expanded(
                        child: Text(
                          l10n.remindersTitle,
                          style: theme.textTheme.titleMedium?.copyWith(
                            color: scheme.onSecondaryContainer,
                          ),
                        ),
                      ),
                    ],
                  ),
                  const SizedBox(height: RelaySpacing.sm),
                  Text(
                    line,
                    style: theme.textTheme.bodyMedium?.copyWith(
                      color: scheme.onSecondaryContainer,
                    ),
                  ),
                ],
              ),
            ),
          ),
        ),
      ),
    );
  }

  static String _line(
    BuildContext context,
    ReminderSections sections,
    DateTime now,
  ) {
    final l10n = AppLocalizations.of(context);
    if (sections.now.isNotEmpty) {
      return l10n.remindersTileDue(sections.now.length);
    }
    final next = sections.comingUp.firstOrNull;
    if (next == null) return l10n.remindersEmptyTitle;
    return l10n.remindersTileNext(_short(next), _when(context, next, now));
  }

  static String _short(Reminder reminder) {
    final short = cutAtWord(reminder.text, _textLimit);
    return short == reminder.text ? short : '$short…';
  }

  static String _when(BuildContext context, Reminder next, DateTime now) =>
      reminderDaysAhead(next.dueAt, now) == 0
      ? AppLocalizations.of(context)
            .remindersTileAround(reminderClock(context, next.dueAt))
      : reminderWhen(context, next.dueAt, now);
}
