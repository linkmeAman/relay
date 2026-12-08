import 'package:material_ui/material_ui.dart';

import '../tokens/relay_colors.dart';
import '../tokens/relay_radius.dart';
import '../tokens/relay_spacing.dart';
import '../tokens/relay_typography.dart';

/// Light and dark Material 3 themes (UID-001, UID-003).
abstract final class AppTheme {
  static ThemeData light() => _build(RelayColors.light);

  static ThemeData dark() => _build(RelayColors.dark);

  static ThemeData _build(ColorScheme scheme) {
    final base = ThemeData(useMaterial3: true, colorScheme: scheme);
    return base.copyWith(
      textTheme: base.textTheme.copyWith(
        titleLarge: base.textTheme.titleLarge?.copyWith(
          fontSize: RelayTypography.titleSize,
          fontWeight: FontWeight.w600,
        ),
      ),
      filledButtonTheme: FilledButtonThemeData(
        style: FilledButton.styleFrom(
          minimumSize: const Size.fromHeight(RelaySpacing.touchTarget),
          shape: const RoundedRectangleBorder(
            borderRadius: BorderRadius.all(
              Radius.circular(RelayRadius.medium),
            ),
          ),
        ),
      ),
      inputDecorationTheme: InputDecorationTheme(
        border: OutlineInputBorder(
          borderRadius: BorderRadius.circular(RelayRadius.medium),
        ),
      ),
    );
  }
}
