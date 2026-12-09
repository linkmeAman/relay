import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart';

/// Asset paths of the bundled font licences (ADR-030).
abstract final class RelayFontLicenses {
  static const String inter = 'assets/fonts/OFL-Inter.txt';
  static const String sora = 'assets/fonts/OFL-Sora.txt';

  /// Adds the SIL OFL 1.1 licences of Inter and Sora to the app's licence
  /// page. Call once from `main.dart`; the files load lazily.
  static void register({AssetBundle? bundle}) {
    final source = bundle ?? rootBundle;
    LicenseRegistry.addLicense(() async* {
      yield LicenseEntryWithLineBreaks(const [
        'Inter',
      ], await source.loadString(inter));
      yield LicenseEntryWithLineBreaks(const [
        'Sora',
      ], await source.loadString(sora));
    });
  }
}
