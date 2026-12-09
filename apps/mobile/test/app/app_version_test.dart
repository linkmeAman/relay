import 'package:flutter_test/flutter_test.dart';
import 'package:relay/app/app_version.dart';

void main() {
  test('a build without RELAY_VERSION shows the dev fallback', () {
    expect(appVersion, appVersionFallback);
    expect(appVersionFallback, 'dev');
  });

  test('an empty or blank RELAY_VERSION falls back to dev', () {
    expect(resolveAppVersion(''), 'dev');
    expect(resolveAppVersion('   '), 'dev');
  });

  test('a release tag is shown as passed, trimmed', () {
    expect(resolveAppVersion('0.1.0'), '0.1.0');
    expect(resolveAppVersion(' 0.2.0-rc.1 '), '0.2.0-rc.1');
  });
}
