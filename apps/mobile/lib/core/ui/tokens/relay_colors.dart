import 'package:material_ui/material_ui.dart';

import 'relay_semantic_colors.dart';

/// Color tokens of the "Baton" design language (ADR-030, UID-002, UID-003).
///
/// Both schemes set every role explicitly instead of deriving it from a seed,
/// so the brand stays exact; every text pair is checked for WCAG 2.2 AA in
/// `test/core/ui/tokens/contrast_test.dart` (UID-007). Dynamic (wallpaper)
/// color is off.
abstract final class RelayColors {
  /// Ember, the brand color: primary in light, the splash background.
  static const Color ember = Color(0xFFC2381A);

  /// Warm near-black: dark surface and dark splash background.
  static const Color ink = Color(0xFF17120F);

  static const ColorScheme light = ColorScheme(
    brightness: Brightness.light,
    primary: ember,
    onPrimary: Color(0xFFFFFFFF),
    primaryContainer: Color(0xFFFFDBCF),
    onPrimaryContainer: Color(0xFF5E2B1D),
    secondary: Color(0xFF2B2E83),
    onSecondary: Color(0xFFFFFFFF),
    secondaryContainer: Color(0xFFE0E0FF),
    onSecondaryContainer: Color(0xFF14165C),
    tertiary: Color(0xFF7A5200),
    onTertiary: Color(0xFFFFFFFF),
    tertiaryContainer: Color(0xFFFFDDB0),
    onTertiaryContainer: Color(0xFF281800),
    error: Color(0xFFB3261E),
    onError: Color(0xFFFFFFFF),
    errorContainer: Color(0xFFF9DEDC),
    onErrorContainer: Color(0xFF410E0B),
    surface: Color(0xFFFFF8F4),
    onSurface: Color(0xFF1A1410),
    onSurfaceVariant: Color(0xFF5C534D),
    surfaceContainerLowest: Color(0xFFFFFFFF),
    surfaceContainerLow: Color(0xFFFCF1EB),
    surfaceContainer: Color(0xFFF7EBE4),
    surfaceContainerHigh: Color(0xFFF1E5DE),
    surfaceContainerHighest: Color(0xFFEBDFD8),
    outline: Color(0xFF857770),
    outlineVariant: Color(0xFFD8C9C1),
    inverseSurface: Color(0xFF362F2B),
    onInverseSurface: Color(0xFFFBEEE8),
    inversePrimary: Color(0xFFFFB59F),
    surfaceTint: ember,
    shadow: Color(0xFF000000),
    scrim: Color(0xFF000000),
  );

  static const ColorScheme dark = ColorScheme(
    brightness: Brightness.dark,
    primary: Color(0xFFFF8A65),
    onPrimary: Color(0xFF3A0A00),
    primaryContainer: Color(0xFF7A2410),
    onPrimaryContainer: Color(0xFFFFDBCF),
    secondary: Color(0xFFBEC2FF),
    onSecondary: Color(0xFF1A1D6E),
    secondaryContainer: Color(0xFF2F3388),
    onSecondaryContainer: Color(0xFFE0E0FF),
    tertiary: Color(0xFFFFB952),
    onTertiary: Color(0xFF432C00),
    tertiaryContainer: Color(0xFF5C3A00),
    onTertiaryContainer: Color(0xFFFFDDB0),
    error: Color(0xFFF2B8B5),
    onError: Color(0xFF601410),
    errorContainer: Color(0xFF8C1D18),
    onErrorContainer: Color(0xFFF9DEDC),
    surface: ink,
    onSurface: Color(0xFFF4EDE9),
    onSurfaceVariant: Color(0xFFD3C4BC),
    surfaceContainerLowest: Color(0xFF110D0B),
    surfaceContainerLow: Color(0xFF1F1A17),
    surfaceContainer: Color(0xFF241E1B),
    surfaceContainerHigh: Color(0xFF2F2825),
    surfaceContainerHighest: Color(0xFF3A3330),
    outline: Color(0xFFA08D85),
    outlineVariant: Color(0xFF52443D),
    inverseSurface: Color(0xFFF4EDE9),
    onInverseSurface: Color(0xFF362F2B),
    inversePrimary: ember,
    surfaceTint: Color(0xFFFF8A65),
    shadow: Color(0xFF000000),
    scrim: Color(0xFF000000),
  );

  /// Status, bubble, badge, avatar and splash roles (`design/10` §2.2).
  static const RelaySemanticColors lightSemantic = RelaySemanticColors(
    success: Color(0xFF1B6E2C),
    successContainer: Color(0xFFC9F0CF),
    onSuccessContainer: Color(0xFF0B3D16),
    warning: Color(0xFF7A5200),
    bubbleOutgoing: ember,
    onBubbleOutgoing: Color(0xFFFFFFFF),
    bubbleOutgoingMeta: Color(0xFFFFFFFF),
    bubbleIncoming: Color(0xFFF1E5DE),
    onBubbleIncoming: Color(0xFF1A1410),
    bubbleIncomingMeta: Color(0xFF5C534D),
    bubbleFailed: Color(0xFFF9DEDC),
    onBubbleFailed: Color(0xFF410E0B),
    unreadBadge: ember,
    onUnreadBadge: Color(0xFFFFFFFF),
    avatarPalette: [
      (Color(0xFFFFDBCF), Color(0xFF5E2B1D)),
      (Color(0xFFE0E0FF), Color(0xFF14165C)),
      (Color(0xFFC8EDE6), Color(0xFF0B3B34)),
      (Color(0xFFFFE0B2), Color(0xFF4A2C00)),
      (Color(0xFFF3D9F0), Color(0xFF4B1546)),
      (Color(0xFFDDEBC8), Color(0xFF253A0A)),
    ],
    brandSplash: ember,
    brandGlyphOnSplash: Color(0xFFFFFFFF),
  );

  static const RelaySemanticColors darkSemantic = RelaySemanticColors(
    success: Color(0xFF8ADB9A),
    successContainer: Color(0xFF1E4D28),
    onSuccessContainer: Color(0xFFC9F0CF),
    warning: Color(0xFFFFB952),
    bubbleOutgoing: Color(0xFF7A2410),
    onBubbleOutgoing: Color(0xFFFFE6DC),
    bubbleOutgoingMeta: Color(0xFFF5C2B2),
    bubbleIncoming: Color(0xFF2F2825),
    onBubbleIncoming: Color(0xFFF4EDE9),
    bubbleIncomingMeta: Color(0xFFD3C4BC),
    bubbleFailed: Color(0xFF8C1D18),
    onBubbleFailed: Color(0xFFF9DEDC),
    unreadBadge: Color(0xFFFF8A65),
    onUnreadBadge: Color(0xFF3A0A00),
    avatarPalette: [
      (Color(0xFF5E2B1D), Color(0xFFFFDBCF)),
      (Color(0xFF2F3388), Color(0xFFE0E0FF)),
      (Color(0xFF1E4D45), Color(0xFFC8EDE6)),
      (Color(0xFF5C3A00), Color(0xFFFFE0B2)),
      (Color(0xFF5E2759), Color(0xFFF3D9F0)),
      (Color(0xFF344A1A), Color(0xFFDDEBC8)),
    ],
    brandSplash: ink,
    brandGlyphOnSplash: Color(0xFFFF8A65),
  );
}
