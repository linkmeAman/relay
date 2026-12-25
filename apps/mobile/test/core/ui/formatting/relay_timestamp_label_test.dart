import 'package:flutter/widgets.dart';
import 'package:intl/date_symbol_data_local.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:relay/core/ui/formatting/relay_timestamp_label.dart';

void main() {
  setUpAll(() async {
    await initializeDateFormatting('en');
    await initializeDateFormatting('de');
  });

  const locale = Locale('en');
  final now = DateTime(2026, 12, 9, 14, 30);

  test('today shows a time', () {
    final label = relayTimestampLabel(
      DateTime(2026, 12, 9, 9, 5),
      locale: locale,
      use24HourFormat: false,
      now: now,
    );
    expect(label, '9:05\u202fAM');
  });

  test('this week shows a weekday', () {
    final label = relayTimestampLabel(
      DateTime(2026, 12, 7, 9, 5),
      locale: locale,
      use24HourFormat: false,
      now: now,
    );
    expect(label, 'Monday');
  });

  test('a bubble always shows a clock time', () {
    final label = relayClockLabel(
      DateTime(2026, 12, 7, 20, 15),
      locale: locale,
      use24HourFormat: false,
    );
    expect(label, '8:15\u202fPM');
  });

  test('older shows a date', () {
    final label = relayTimestampLabel(
      DateTime(2026, 11, 2, 9, 5),
      locale: locale,
      use24HourFormat: false,
      now: now,
    );
    expect(label, 'Nov 2, 2026');
  });

  group('the phone clock setting', () {
    String clock(DateTime when, String language, {required bool use24Hour}) =>
        relayClockLabel(
          when,
          locale: Locale(language),
          use24HourFormat: use24Hour,
        );
    final evening = DateTime(2026, 12, 7, 20, 15);
    final midnight = DateTime(2026, 12, 7, 0, 5);

    test('24 hours in a 12-hour language', () {
      expect(clock(evening, 'en', use24Hour: true), '20:15');
      expect(clock(midnight, 'en', use24Hour: true), '00:05');
    });

    test('12 hours in a 24-hour language', () {
      expect(clock(evening, 'de', use24Hour: false), '8:15\u202fPM');
      expect(clock(midnight, 'de', use24Hour: false), '12:05\u202fAM');
    });

    test('the setting and the language agree', () {
      expect(clock(evening, 'en', use24Hour: false), '8:15\u202fPM');
      expect(clock(evening, 'de', use24Hour: true), '20:15');
    });

    test('a list time follows it today; days and dates stay', () {
      String label(DateTime when) => relayTimestampLabel(
        when,
        locale: locale,
        use24HourFormat: true,
        now: now,
        yesterdayLabel: 'Yesterday',
      );
      expect(label(DateTime(2026, 12, 9, 9, 5)), '09:05');
      expect(label(DateTime(2026, 12, 8, 20, 15)), 'Yesterday');
      expect(label(DateTime(2026, 12, 7, 20, 15)), 'Mon');
      expect(label(DateTime(2026, 11, 2, 20, 15)), 'Nov 2');
      expect(label(DateTime(2025, 11, 2, 20, 15)), 'Nov 2, 2025');
    });
  });
}
