import 'reminder_models.dart';

/// How long a done reminder stays on the list.
const Duration reminderDoneShown = Duration(days: 30);

/// The three parts of the list at one moment.
class ReminderSections {
  const ReminderSections({
    required this.now,
    required this.comingUp,
    required this.done,
  });

  factory ReminderSections.of(List<Reminder> reminders, DateTime now) {
    int byDue(Reminder a, Reminder b) => a.dueAt.compareTo(b.dueAt);
    final open = reminders.where((each) => !each.isDone).toList()..sort(byDue);
    final oldest = now.subtract(reminderDoneShown);
    return ReminderSections(
      now: [
        for (final each in open)
          if (!each.dueAt.isAfter(now)) each,
      ],
      comingUp: [
        for (final each in open)
          if (each.dueAt.isAfter(now)) each,
      ],
      done: [
        for (final each in reminders)
          if (each.doneAt case final at? when at.isAfter(oldest)) each,
      ]..sort((a, b) => b.doneAt!.compareTo(a.doneAt!)),
    );
  }

  /// Due or overdue, the oldest first.
  final List<Reminder> now;

  /// Later than now, the next one first.
  final List<Reminder> comingUp;

  /// Done in the last 30 days, the newest first.
  final List<Reminder> done;

  bool get hasOpen => now.isNotEmpty || comingUp.isNotEmpty;
  bool get isEmpty => !hasOpen && done.isEmpty;
}
