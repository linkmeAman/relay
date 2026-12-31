import 'reminder_models.dart';

/// What a reminder card in a chat shows. Nothing here says whether the other
/// person added it: nobody is told.
enum ReminderCardState {
  /// Not known yet whether it is on my list.
  unknown,

  /// Somebody offers it to me.
  offered,

  /// I said no during this visit.
  refused,

  /// Open on my list.
  mine,

  /// I sent it and took it off my own list.
  sent,
  done,

  /// Its time is over and it is not on my list.
  passed,
}

/// [mine] is the reminder with the card's id on my own list, if there is one,
/// and [known] says whether that list was read.
ReminderCardState reminderCardState({
  required Reminder? mine,
  required bool known,
  required bool sentByMe,
  required DateTime dueAt,
  required DateTime now,
  required bool refused,
}) {
  if (mine != null) {
    return mine.isDone ? ReminderCardState.done : ReminderCardState.mine;
  }
  if (!known) return ReminderCardState.unknown;
  if (!dueAt.isAfter(now)) return ReminderCardState.passed;
  if (sentByMe) return ReminderCardState.sent;
  return refused ? ReminderCardState.refused : ReminderCardState.offered;
}
