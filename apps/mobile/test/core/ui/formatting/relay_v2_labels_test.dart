import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:intl/date_symbol_data_local.dart';
import 'package:relay/core/ui/formatting/relay_timestamp_label.dart';

/// The Baton formats of `design/11` §8, used when the caller passes the ARB
/// "Today" / "Yesterday" words.
void main() {
  setUpAll(() => initializeDateFormatting('en'));

  const locale = Locale('en');
  final now = DateTime(2026, 12, 9, 14, 30);

  group('chat-row time', () {
    String label(DateTime when) => relayTimestampLabel(
      when,
      locale: locale,
      use24HourFormat: false,
      now: now,
      yesterdayLabel: 'Yesterday',
    );

    test('today is a clock time', () {
      expect(label(DateTime(2026, 12, 9, 9, 5)), '9:05\u202fAM');
    });

    test('yesterday is the ARB word', () {
      expect(label(DateTime(2026, 12, 8, 23, 59)), 'Yesterday');
    });

    test('within the last 6 days is a short weekday', () {
      expect(label(DateTime(2026, 12, 7, 9, 5)), 'Mon');
      expect(label(DateTime(2026, 12, 3, 9, 5)), 'Thu');
    });

    test('a week or more in the same year is month and day', () {
      expect(label(DateTime(2026, 12, 2, 9, 5)), 'Dec 2');
      expect(label(DateTime(2026, 1, 15, 9, 5)), 'Jan 15');
    });

    test('another year adds the year', () {
      expect(label(DateTime(2025, 12, 31, 9, 5)), 'Dec 31, 2025');
    });
  });

  group('day chip', () {
    String label(DateTime when) => relayDayLabel(
      when,
      locale: locale,
      now: now,
      todayLabel: 'Today',
      yesterdayLabel: 'Yesterday',
    );

    test('today and yesterday are ARB words', () {
      expect(label(DateTime(2026, 12, 9, 1)), 'Today');
      expect(label(DateTime(2026, 12, 8, 1)), 'Yesterday');
    });

    test('within the last 6 days is the full weekday', () {
      expect(label(DateTime(2026, 12, 4, 1)), 'Friday');
    });

    test('older in the same year is the month and day', () {
      expect(label(DateTime(2026, 3, 1, 1)), 'March 1');
    });

    test('another year adds the year', () {
      expect(label(DateTime(2024, 2, 29, 1)), 'February 29, 2024');
    });
  });

  test('without the ARB words the G2 formats stay', () {
    expect(
      relayTimestampLabel(
        DateTime(2026, 12, 8, 9),
        locale: locale,
        use24HourFormat: false,
        now: now,
      ),
      'Tuesday',
    );
    expect(
      relayDayLabel(DateTime(2026, 12, 8, 9), locale: locale),
      'Tuesday, December 8, 2026',
    );
  });
}
