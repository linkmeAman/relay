import 'package:material_ui/material_ui.dart';

import 'relay_semantic_colors.dart';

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

  /// Status and chat-bubble roles, chosen to meet UID-007 on the surfaces.
  static final RelaySemanticColors lightSemantic =
      RelaySemanticColors.fromScheme(
        light,
        success: const Color(0xFF1B6E2C),
        warning: const Color(0xFF7A5200),
      );

  static final RelaySemanticColors darkSemantic =
      RelaySemanticColors.fromScheme(
        dark,
        success: const Color(0xFF8ADB9A),
        warning: const Color(0xFFFFB952),
      );
}
