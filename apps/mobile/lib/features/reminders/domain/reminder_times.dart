/// The times one tap sets.
enum ReminderQuickTime { inOneHour, thisEvening, tonight, tomorrowMorning }

typedef ReminderQuickOption = ({ReminderQuickTime kind, DateTime at});

/// The quick times at [now]. This evening is 18:00; from 17:00 on it is
/// tonight, 21:00, and from 20:30 on there is none.
List<ReminderQuickOption> reminderQuickTimes(DateTime now) {
  final tonightFrom = reminderTimeOn(now, hour: 17);
  final eveningEnds = reminderTimeOn(now, hour: 20, minute: 30);
  return [
    (kind: ReminderQuickTime.inOneHour, at: _oneHourFrom(now)),
    if (now.isBefore(tonightFrom))
      (kind: ReminderQuickTime.thisEvening, at: reminderTimeOn(now, hour: 18))
    else if (now.isBefore(eveningEnds))
      (kind: ReminderQuickTime.tonight, at: reminderTimeOn(now, hour: 21)),
    (
      kind: ReminderQuickTime.tomorrowMorning,
      at: reminderTimeOn(
        DateTime(now.year, now.month, now.day + 1, 12),
        hour: 9,
      ),
    ),
  ];
}

/// The time that [option] sets when it is tapped at [now]. The options on the
/// screen can be a minute old, and an hour is never less than an hour.
DateTime reminderQuickTimeAt(ReminderQuickOption option, DateTime now) =>
    option.kind == ReminderQuickTime.inOneHour ? _oneHourFrom(now) : option.at;

/// The moment a clock on the wall shows [hour]:[minute] on [day]. An hour that
/// the change to summer time skips gives the moment that really comes, one hour
/// later on the clock; callers show the returned time, never the asked one.
DateTime reminderTimeOn(DateTime day, {required int hour, int minute = 0}) =>
    DateTime(day.year, day.month, day.day, hour, minute);

/// One hour from [now], up to the next full minute. Counted from the moment, not
/// built from its parts: an hour that comes twice stays the right one.
DateTime _oneHourFrom(DateTime now) {
  final over = Duration(
    seconds: now.second,
    milliseconds: now.millisecond,
    microseconds: now.microsecond,
  );
  return now.add(
    over == Duration.zero
        ? const Duration(hours: 1)
        : const Duration(hours: 1, minutes: 1) - over,
  );
}

/// Whole calendar days on this phone from [now] to [time]; 0 is today, -1
/// yesterday.
int reminderDaysAhead(DateTime time, DateTime now) {
  final to = time.toLocal();
  final from = now.toLocal();
  return DateTime.utc(
    to.year,
    to.month,
    to.day,
  ).difference(DateTime.utc(from.year, from.month, from.day)).inDays;
}
