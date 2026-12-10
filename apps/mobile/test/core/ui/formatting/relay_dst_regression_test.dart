import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:intl/date_symbol_data_local.dart';
import 'package:relay/core/ui/formatting/relay_timestamp_label.dart';

void main() {
  setUpAll(() => initializeDateFormatting('en'));
  // Run with TZ=America/New_York to exercise the 23-hour spring-forward day.
  test('calendar labels survive spring-forward and fall-back', () {
    for (final (now, yesterday) in [
      (DateTime(2026, 3, 9, 12), DateTime(2026, 3, 8, 12)),
      (DateTime(2026, 11, 2, 12), DateTime(2026, 11, 1, 12)),
    ]) {
      expect(
        relayTimestampLabel(
          yesterday,
          locale: const Locale('en'),
          now: now,
          yesterdayLabel: 'Yesterday',
        ),
        'Yesterday',
      );
      expect(
        relayDayLabel(
          yesterday,
          locale: const Locale('en'),
          now: now,
          todayLabel: 'Today',
          yesterdayLabel: 'Yesterday',
        ),
        'Yesterday',
      );
    }
  });
}
