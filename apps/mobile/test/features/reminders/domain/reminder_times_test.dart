import 'dart:io';

import 'package:flutter_test/flutter_test.dart';
import 'package:relay/features/reminders/domain/reminder_times.dart';

void main() {
  Map<ReminderQuickTime, DateTime> at(DateTime now) => {
    for (final option in reminderQuickTimes(now)) option.kind: option.at,
  };

  test('in the afternoon: one hour, this evening, tomorrow morning', () {
    expect(at(DateTime(2026, 12, 31, 15, 20, 40, 5)), {
      ReminderQuickTime.inOneHour: DateTime(2026, 12, 31, 16, 21),
      ReminderQuickTime.thisEvening: DateTime(2026, 12, 31, 18),
      ReminderQuickTime.tomorrowMorning: DateTime(2027, 1, 1, 9),
    });
  });

  test('the evening turns into tonight at 17:00 and is gone at 20:30', () {
    final day = DateTime(2026, 5, 4);
    DateTime clock(int hour, int minute) =>
        reminderTimeOn(day, hour: hour, minute: minute);
    expect(
      at(clock(16, 59))[ReminderQuickTime.thisEvening],
      DateTime(2026, 5, 4, 18),
    );
    for (final now in [clock(17, 0), clock(20, 29)]) {
      expect(at(now)[ReminderQuickTime.thisEvening], isNull, reason: '$now');
      expect(at(now)[ReminderQuickTime.tonight], DateTime(2026, 5, 4, 21));
    }
    for (final now in [clock(20, 30), clock(23, 59)]) {
      expect(at(now).keys, [
        ReminderQuickTime.inOneHour,
        ReminderQuickTime.tomorrowMorning,
      ], reason: '$now');
    }
  });

  test('every quick time is later than now, at any minute of a day', () {
    for (var minute = 0; minute < 24 * 60; minute += 1) {
      final now = DateTime(2026, 5, 4, 0, minute, 59);
      for (final option in reminderQuickTimes(now)) {
        expect(option.at.isAfter(now), isTrue, reason: '$now ${option.kind}');
      }
    }
  });

  test('one hour is never less, up to the next full minute', () {
    final hour = DateTime(2026, 12, 31, 15);
    final old = reminderQuickTimes(hour).first;
    expect(old.at, DateTime(2026, 12, 31, 16));
    for (final now in [
      hour.add(const Duration(microseconds: 1)),
      hour.add(const Duration(seconds: 59)),
    ]) {
      final at = reminderQuickTimes(now).first.at;
      expect(at, DateTime(2026, 12, 31, 16, 1), reason: '$now');
      expect(reminderQuickTimeAt(old, now), at, reason: 'a minute-old option');
    }
  });

  test('days ahead are calendar days', () {
    final now = DateTime(2026, 12, 31, 23, 59);
    expect(reminderDaysAhead(DateTime(2027, 1, 1, 0, 1), now), 1);
    expect(reminderDaysAhead(DateTime(2026, 12, 31), now), 0);
    expect(reminderDaysAhead(DateTime(2026, 12, 30, 23, 59), now), -1);
  });

  // CI runs the DST step with TZ=America/New_York; elsewhere these times are
  // ordinary ones.
  test('an hour that summer time skips gives the real time', () {
    if (Platform.environment['RELAY_REQUIRE_DST'] != '1') return;
    final at = reminderTimeOn(DateTime(2026, 3, 8), hour: 2, minute: 30);
    expect((at.hour, at.minute), (3, 30));
  });

  test('one hour later is one real hour, also when the clock goes back', () {
    // 05:30 UTC is 1:30 in New York, an hour before that comes again.
    final now = DateTime.fromMillisecondsSinceEpoch(
      DateTime.utc(2026, 11, 1, 5, 30).millisecondsSinceEpoch,
    );
    final at = reminderQuickTimes(now).first.at;
    expect(at.difference(now), const Duration(hours: 1));
  });
}
