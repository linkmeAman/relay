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

/// The clock time of [local] on the phone's 12- or 24-hour clock (UID-015).
///
/// `jm` alone follows the language, not the phone: a 24-hour language needs an
/// explicit pattern to show 12 hours.
String _clock(
  DateTime local, {
  required String tag,
  required bool use24HourFormat,
}) {
  if (use24HourFormat) return DateFormat.Hm(tag).format(local);
  final byLanguage = DateFormat.jm(tag);
  final is24HourLanguage = byLanguage.pattern!.contains('H');
  return (is24HourLanguage ? DateFormat('h:mm\u202fa', tag) : byLanguage)
      .format(local);
}

/// Formats an authoritative server timestamp for lists and chat rows (UID-015).
///
/// The value is shown in the device's locale and time zone. With
/// [yesterdayLabel] (the ARB "Yesterday") it follows `design/11` §8: a clock
/// time today, [yesterdayLabel], `E` (short weekday) within the last 6 days, `MMMd` in the same
/// year, `yMMMd` otherwise. Without it, the G2 screens keep their format: a
/// time today, a weekday for the last seven days, a date for anything older.
/// [use24HourFormat] is the phone's setting
/// (`MediaQuery.alwaysUse24HourFormatOf`) and changes only clock times.
/// [now] is injectable so the behaviour can be tested.
/// `initializeDateFormatting` must have run for [locale] first (see
/// `main.dart` and the tests).
String relayTimestampLabel(
  DateTime when, {
  required Locale locale,
  required bool use24HourFormat,
  DateTime? now,
  String? yesterdayLabel,
}) {
  final local = when.toLocal();
  final today = (now ?? DateTime.now()).toLocal();
  final days = _daysAgo(local, today);
  final tag = locale.toLanguageTag();
  if (days == 0) {
    return _clock(local, tag: tag, use24HourFormat: use24HourFormat);
  }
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
/// [use24HourFormat] is the phone's setting, as in [relayTimestampLabel].
String relayClockLabel(
  DateTime when, {
  required Locale locale,
  required bool use24HourFormat,
}) {
  return _clock(
    when.toLocal(),
    tag: locale.toLanguageTag(),
    use24HourFormat: use24HourFormat,
  );
}

/// The full date of [when] in words, for a day that matters by itself, such as
/// the start of a chat: always day, month and year, never "Today", a weekday or
/// a time (UID-015).
String relayFullDateLabel(DateTime when, {required Locale locale}) =>
    DateFormat.yMMMMd(locale.toLanguageTag()).format(when.toLocal());
