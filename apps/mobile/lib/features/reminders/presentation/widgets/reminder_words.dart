import 'package:flutter/widgets.dart';
import 'package:intl/intl.dart';

import '../../../../core/errors/relay_error_text.dart';
import '../../../../core/errors/relay_failure.dart';
import '../../../../core/l10n/app_localizations.dart';
import '../../../../core/ui/formatting/relay_shown_name.dart';
import '../../../../core/ui/formatting/relay_timestamp_label.dart';
import '../../domain/reminder_models.dart';
import '../../domain/reminder_text.dart';
import '../../domain/reminder_times.dart';

/// The other person of a chat, as the pages write it.
String reminderPerson(BuildContext context, String handle) =>
    shownName(context, '@$handle');

/// The clock time of [at] in the phone's own way.
String reminderClock(BuildContext context, DateTime at) => relayClockLabel(
  at,
  locale: Localizations.localeOf(context),
  use24HourFormat: MediaQuery.alwaysUse24HourFormatOf(context),
);

/// [at] in words: "Today, around 18:00" while it is still to come, because an
/// alert may be some minutes late, and "Yesterday, 9:00" when it is over.
String reminderWhen(BuildContext context, DateTime at, DateTime now) {
  final l10n = AppLocalizations.of(context);
  final day = _day(context, at, now);
  final time = reminderClock(context, at);
  return at.isAfter(now)
      ? l10n.remindersWhenAround(day, time)
      : l10n.remindersWhenPast(day, time);
}

String _day(BuildContext context, DateTime at, DateTime now) {
  final l10n = AppLocalizations.of(context);
  final tag = Localizations.localeOf(context).toLanguageTag();
  final local = at.toLocal();
  return switch (reminderDaysAhead(at, now)) {
    0 => l10n.uiToday,
    1 => l10n.remindersTomorrow,
    -1 => l10n.uiYesterday,
    > 1 && < 7 => DateFormat.EEEE(tag).format(local),
    _ when local.year == now.toLocal().year => DateFormat.MMMEd(
      tag,
    ).format(local),
    _ => DateFormat.yMMMEd(tag).format(local),
  };
}

String reminderQuickLabel(BuildContext context, ReminderQuickOption option) {
  final l10n = AppLocalizations.of(context);
  return switch (option.kind) {
    ReminderQuickTime.inOneHour => l10n.remindersInOneHour,
    ReminderQuickTime.thisEvening => l10n.remindersThisEvening,
    ReminderQuickTime.tonight => l10n.remindersTonight(
      reminderClock(context, option.at),
    ),
    ReminderQuickTime.tomorrowMorning => l10n.remindersTomorrowMorning,
  };
}

String reminderProblemText(AppLocalizations l10n, ReminderProblem problem) =>
    switch (problem) {
      ReminderProblem.full => l10n.remindersErrorFull(reminderOpenLimit),
      ReminderProblem.textEmpty => l10n.remindersErrorNoText,
      ReminderProblem.textTooLong => l10n.remindersErrorTextTooLong(
        reminderTextLimit,
      ),
      ReminderProblem.timePast => l10n.remindersErrorTimePast,
      ReminderProblem.cannotShare => l10n.remindersErrorCannotShare,
      ReminderProblem.other => l10n.remindersErrorOther,
    };

/// A plain sentence for whatever a change of a reminder threw (UID-041).
String reminderErrorText(AppLocalizations l10n, Object error) =>
    switch (error) {
      ReminderFailure(:final problem) => reminderProblemText(l10n, problem),
      RelayFailure() => relayFailureText(l10n, error),
      _ => l10n.remindersErrorOther,
    };
