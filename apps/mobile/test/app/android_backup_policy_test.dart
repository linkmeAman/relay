import 'dart:io';

import 'package:flutter_test/flutter_test.dart';

File _androidFile(String path) {
  final local = File('android/$path');
  return local.existsSync() ? local : File('apps/mobile/android/$path');
}

void main() {
  test('AndroidManifest disables backup and transfer rules', () {
    final manifest = _androidFile('app/src/main/AndroidManifest.xml')
        .readAsStringSync();
    final application = RegExp(r'<application\b[^>]*>')
        .firstMatch(manifest)
        ?.group(0);

    expect(application, isNotNull);
    expect(application, contains('android:allowBackup="false"'));
    expect(application, contains('android:fullBackupContent="false"'));
    expect(
      application,
      contains('android:dataExtractionRules="@xml/data_extraction_rules"'),
    );
  });

  test(
    'data extraction rules exclude every domain from backup and transfer',
    () {
      final rules = _androidFile(
        'app/src/main/res/xml/data_extraction_rules.xml',
      ).readAsStringSync();
      const domains = [
        'root',
        'file',
        'database',
        'sharedpref',
        'external',
        'device_root',
        'device_file',
        'device_database',
        'device_sharedpref',
      ];

      for (final section in ['cloud-backup', 'device-transfer']) {
        final body = RegExp(
          '<$section\\b[^>]*>(.*?)</$section>',
          dotAll: true,
        ).firstMatch(rules)?.group(1);
        expect(body, isNotNull, reason: 'missing $section section');
        for (final domain in domains) {
          expect(
            RegExp('<exclude\\s+domain="$domain"\\s+path="\\."\\s*/>')
                .hasMatch(body!),
            isTrue,
            reason: 'missing $domain exclusion in $section',
          );
        }
      }
    },
  );
}
