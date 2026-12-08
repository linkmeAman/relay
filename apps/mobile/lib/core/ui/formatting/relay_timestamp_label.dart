import 'package:flutter/widgets.dart';
import 'package:intl/intl.dart';

/// Formats an authoritative server timestamp for lists and chat rows (UID-015).
///
/// The value is shown in the device's locale and time zone: a time for today, a
/// weekday for the last seven days, and a date for anything older. [now] is
/// injectable so the behaviour can be tested. `initializeDateFormatting` must
/// have run for [locale] first (see `main.dart` and the tests).
String relayTimestampLabel(
  DateTime when, {
  required Locale locale,
  DateTime? now,
}) {
  final local = when.toLocal();
  final today = (now ?? DateTime.now()).toLocal();
  final days = DateTime(
    today.year,
    today.month,
    today.day,
  ).difference(DateTime(local.year, local.month, local.day)).inDays;
  final tag = locale.toLanguageTag();
  if (days == 0) return DateFormat.jm(tag).format(local);
  if (days > 0 && days < 7) return DateFormat.EEEE(tag).format(local);
  return DateFormat.yMMMd(tag).format(local);
}

/// The label of a day divider in a timeline: the full local date (UID-015).
String relayDayLabel(DateTime when, {required Locale locale}) {
  return DateFormat.yMMMMEEEEd(locale.toLanguageTag()).format(when.toLocal());
}

/// The time shown inside a message bubble: always a clock time, even for
/// messages from earlier days, whose day is already clear from its divider.
String relayClockLabel(DateTime when, {required Locale locale}) {
  return DateFormat.jm(locale.toLanguageTag()).format(when.toLocal());
}
