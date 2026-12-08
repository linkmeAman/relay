import 'package:flutter/widgets.dart';
import 'package:intl/date_symbol_data_local.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:relay/core/ui/formatting/relay_timestamp_label.dart';

void main() {
  setUpAll(() => initializeDateFormatting('en'));

  const locale = Locale('en');
  final now = DateTime(2026, 12, 9, 14, 30);

  test('today shows a time', () {
    final label = relayTimestampLabel(
      DateTime(2026, 12, 9, 9, 5),
      locale: locale,
      now: now,
    );
    expect(label, '9:05\u202fAM');
  });

  test('this week shows a weekday', () {
    final label = relayTimestampLabel(
      DateTime(2026, 12, 7, 9, 5),
      locale: locale,
      now: now,
    );
    expect(label, 'Monday');
  });

  test('a bubble always shows a clock time', () {
    final label = relayClockLabel(
      DateTime(2026, 12, 7, 20, 15),
      locale: locale,
    );
    expect(label, '8:15\u202fPM');
  });

  test('older shows a date', () {
    final label = relayTimestampLabel(
      DateTime(2026, 11, 2, 9, 5),
      locale: locale,
      now: now,
    );
    expect(label, 'Nov 2, 2026');
  });
}
