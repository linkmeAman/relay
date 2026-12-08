import 'package:material_ui/material_ui.dart';

/// Color tokens (UID-002). `ColorScheme.fromSeed` derives a WCAG-oriented,
/// light and dark palette from the single Relay seed color (UID-003).
abstract final class RelayColors {
  static const Color seed = Color(0xFF3A5BDB);

  static final ColorScheme light = ColorScheme.fromSeed(
    seedColor: seed,
    brightness: Brightness.light,
  );

  static final ColorScheme dark = ColorScheme.fromSeed(
    seedColor: seed,
    brightness: Brightness.dark,
  );
}
