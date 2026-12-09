import 'package:material_ui/material_ui.dart';

/// Typography tokens of "Baton" (`design/10` §3, ADR-030, UID-002).
///
/// Sora (bundled, 600/700) carries display and headline styles; Inter
/// (bundled, 400/500/600) everything read at length. Times, counts and codes
/// use tabular figures. Colors come from the theme, never from here.
abstract final class RelayTypography {
  /// G2 app bar title size, kept until the G2 theme moves to the Baton scale.
  static const double titleSize = 22;

  static const String display = 'Sora';
  static const String text = 'Inter';

  static const List<FontFeature> tabular = [FontFeature.tabularFigures()];

  static TextStyle _style(
    String family,
    FontWeight weight,
    double size,
    double lineHeight,
    double letterSpacing, {
    bool tabularFigures = false,
  }) {
    return TextStyle(
      fontFamily: family,
      fontWeight: weight,
      fontSize: size,
      height: lineHeight / size,
      letterSpacing: letterSpacing,
      fontFeatures: tabularFigures ? tabular : null,
    );
  }

  static final TextStyle displaySmall = _style(
    display,
    FontWeight.w700,
    34,
    40,
    -0.5,
  );
  static final TextStyle headlineLarge = _style(
    display,
    FontWeight.w700,
    30,
    36,
    -0.25,
  );
  static final TextStyle headlineMedium = _style(
    display,
    FontWeight.w600,
    26,
    32,
    0,
  );
  static final TextStyle headlineSmall = _style(
    display,
    FontWeight.w600,
    22,
    28,
    0,
  );
  static final TextStyle titleLarge = _style(
    display,
    FontWeight.w600,
    20,
    26,
    0,
  );
  static final TextStyle titleMedium = _style(
    text,
    FontWeight.w600,
    16,
    22,
    0.1,
  );
  static final TextStyle titleSmall = _style(
    text,
    FontWeight.w600,
    14,
    20,
    0.1,
  );
  static final TextStyle bodyLarge = _style(
    text,
    FontWeight.w400,
    16,
    24,
    0.15,
  );
  static final TextStyle bodyMedium = _style(
    text,
    FontWeight.w400,
    14,
    20,
    0.25,
  );
  static final TextStyle bodySmall = _style(text, FontWeight.w400, 12, 16, 0.4);
  static final TextStyle labelLarge = _style(
    text,
    FontWeight.w600,
    15,
    20,
    0.1,
  );
  static final TextStyle labelMedium = _style(
    text,
    FontWeight.w500,
    12,
    16,
    0.5,
    tabularFigures: true,
  );
  static final TextStyle labelSmall = _style(
    text,
    FontWeight.w500,
    11,
    16,
    0.5,
    tabularFigures: true,
  );

  /// The digits of the 6-box code field.
  static final TextStyle code = _style(
    text,
    FontWeight.w600,
    28,
    34,
    0,
    tabularFigures: true,
  );

  /// The M3 text theme; `displayLarge`…`displayMedium` are unused by v2 and
  /// fall back to Sora 700 at the M3 sizes.
  static TextTheme textTheme() {
    return TextTheme(
      displayLarge: _style(display, FontWeight.w700, 57, 64, -0.25),
      displayMedium: _style(display, FontWeight.w700, 45, 52, 0),
      displaySmall: displaySmall,
      headlineLarge: headlineLarge,
      headlineMedium: headlineMedium,
      headlineSmall: headlineSmall,
      titleLarge: titleLarge,
      titleMedium: titleMedium,
      titleSmall: titleSmall,
      bodyLarge: bodyLarge,
      bodyMedium: bodyMedium,
      bodySmall: bodySmall,
      labelLarge: labelLarge,
      labelMedium: labelMedium,
      labelSmall: labelSmall,
    );
  }
}
