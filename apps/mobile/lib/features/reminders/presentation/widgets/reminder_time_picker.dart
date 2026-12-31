import 'package:material_ui/material_ui.dart';

import '../../domain/reminder_times.dart';

/// Asks for a day and then a time. Null when either was closed. The result may
/// be over already, when an earlier time of today was chosen, and an hour that
/// summer time skips gives the real one: callers show what they get.
Future<DateTime?> pickReminderTime(
  BuildContext context, {
  required DateTime now,
  DateTime? initial,
}) async {
  final start = initial != null && initial.isAfter(now)
      ? initial.toLocal()
      : now.add(const Duration(hours: 1));
  // Somebody else can have set a later one: the calendar must hold its day.
  final limit = DateTime(now.year + 2, 12, 31);
  final day = await showDatePicker(
    context: context,
    initialDate: start,
    currentDate: now,
    firstDate: now,
    lastDate: start.isAfter(limit) ? start : limit,
  );
  if (day == null || !context.mounted) return null;
  final time = await showTimePicker(
    context: context,
    initialTime: TimeOfDay.fromDateTime(start),
  );
  if (time == null) return null;
  return reminderTimeOn(day, hour: time.hour, minute: time.minute);
}
