import 'package:flutter/widgets.dart';
import 'package:intl/intl.dart';

/// Whole local calendar days from [when] back to [now] (0 is today).
int _daysAgo(DateTime when, DateTime now) {
  final local = when.toLocal();
  final today = now.toLocal();
  return DateTime.utc(
    today.year,
    today.month,
    today.day,
  ).difference(DateTime.utc(local.year, local.month, local.day)).inDays;
}

/// Formats an authoritative server timestamp for lists and chat rows (UID-015).
///
/// The value is shown in the device's locale and time zone. With
/// [yesterdayLabel] (the ARB "Yesterday") it follows `design/11` §8: `jm`
/// today, [yesterdayLabel], `E` (short weekday) within the last 6 days, `MMMd` in the same
/// year, `yMMMd` otherwise. Without it, the G2 screens keep their format: a
/// time today, a weekday for the last seven days, a date for anything older.
/// [now] is injectable so the behaviour can be tested.
/// `initializeDateFormatting` must have run for [locale] first (see
/// `main.dart` and the tests).
String relayTimestampLabel(
  DateTime when, {
  required Locale locale,
  DateTime? now,
  String? yesterdayLabel,
}) {
  final local = when.toLocal();
  final today = (now ?? DateTime.now()).toLocal();
  final days = _daysAgo(local, today);
  final tag = locale.toLanguageTag();
  if (days == 0) return DateFormat.jm(tag).format(local);
  if (yesterdayLabel == null) {
    if (days > 0 && days < 7) return DateFormat.EEEE(tag).format(local);
    return DateFormat.yMMMd(tag).format(local);
  }
  if (days == 1) return yesterdayLabel;
  if (days > 1 && days < 7) return DateFormat.E(tag).format(local);
  if (local.year == today.year) return DateFormat.MMMd(tag).format(local);
  return DateFormat.yMMMd(tag).format(local);
}

/// The label of a day chip in a timeline (UID-015).
///
/// With [todayLabel] and [yesterdayLabel] (ARB "Today" and "Yesterday") it
/// follows `design/11` §8: those two words, `EEEE` within the last 6 days,
/// `MMMMd` in the same year, `yMMMMd` otherwise. Without them, the G2 format:
/// the full local date.
String relayDayLabel(
  DateTime when, {
  required Locale locale,
  DateTime? now,
  String? todayLabel,
  String? yesterdayLabel,
}) {
  final local = when.toLocal();
  final tag = locale.toLanguageTag();
  if (todayLabel == null || yesterdayLabel == null) {
    return DateFormat.yMMMMEEEEd(tag).format(local);
  }
  final today = (now ?? DateTime.now()).toLocal();
  final days = _daysAgo(local, today);
  if (days == 0) return todayLabel;
  if (days == 1) return yesterdayLabel;
  if (days > 1 && days < 7) return DateFormat.EEEE(tag).format(local);
  if (local.year == today.year) return DateFormat.MMMMd(tag).format(local);
  return DateFormat.yMMMMd(tag).format(local);
}

/// The time shown inside a message bubble: always a clock time, even for
/// messages from earlier days, whose day is already clear from its chip.
String relayClockLabel(DateTime when, {required Locale locale}) {
  return DateFormat.jm(locale.toLanguageTag()).format(when.toLocal());
}
