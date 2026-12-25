import 'dart:io';

import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:intl/date_symbol_data_local.dart';
import 'package:relay/core/ui/formatting/relay_timestamp_label.dart';

void main() {
  setUpAll(() => initializeDateFormatting('en'));
  // Run with TZ=America/New_York to exercise the 23-hour spring-forward day.
  test('the CI DST step really runs in a DST zone', () {
    // CI sets RELAY_REQUIRE_DST with TZ=America/New_York; fail if the zone
    // was not applied, so the DST check below cannot pass vacuously.
    if (Platform.environment['RELAY_REQUIRE_DST'] != '1') return;
    expect(
      DateTime(2026, 7, 1).timeZoneOffset,
      isNot(DateTime(2026, 1, 1).timeZoneOffset),
    );
  });
  test('CI-83 a chat started in the evening in New York', () {
    // Only in a known zone; elsewhere relay_v2_labels_test.dart compares.
    if (Platform.environment['RELAY_REQUIRE_DST'] != '1') return;
    expect(
      relayFullDateLabel(
        DateTime.utc(2026, 5, 2, 3, 30),
        locale: const Locale('en'),
      ),
      'May 1, 2026',
    );
  });
  test('calendar labels survive spring-forward and fall-back', () {
    for (final (now, yesterday) in [
      (DateTime(2026, 3, 9, 12), DateTime(2026, 3, 8, 12)),
      (DateTime(2026, 11, 2, 12), DateTime(2026, 11, 1, 12)),
    ]) {
      expect(
        relayTimestampLabel(
          yesterday,
          locale: const Locale('en'),
          use24HourFormat: false,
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
