import 'package:material_ui/material_ui.dart';

import '../tokens/relay_colors.dart';
import '../tokens/relay_radius.dart';
import '../tokens/relay_semantic_colors.dart';
import '../tokens/relay_spacing.dart';
import '../tokens/relay_typography.dart';

/// Light and dark Material 3 themes, built only from tokens (UID-001,
/// UID-003). The app follows the system brightness.
abstract final class AppTheme {
  static ThemeData light() =>
      _build(RelayColors.light, RelayColors.lightSemantic);

  static ThemeData dark() => _build(RelayColors.dark, RelayColors.darkSemantic);

  static ThemeData _build(ColorScheme scheme, RelaySemanticColors semantic) {
    final radius = BorderRadius.circular(RelayRadius.medium);
    const minTarget = Size(RelaySpacing.touchTarget, RelaySpacing.touchTarget);
    final base = ThemeData(
      useMaterial3: true,
      colorScheme: scheme,
      extensions: [semantic],
    );
    return base.copyWith(
      textTheme: base.textTheme.copyWith(
        titleLarge: base.textTheme.titleLarge?.copyWith(
          fontSize: RelayTypography.titleSize,
          fontWeight: FontWeight.w600,
        ),
      ),
      filledButtonTheme: FilledButtonThemeData(
        style: FilledButton.styleFrom(
          minimumSize: minTarget,
          shape: RoundedRectangleBorder(borderRadius: radius),
        ),
      ),
      outlinedButtonTheme: OutlinedButtonThemeData(
        style: OutlinedButton.styleFrom(
          minimumSize: minTarget,
          shape: RoundedRectangleBorder(borderRadius: radius),
        ),
      ),
      textButtonTheme: TextButtonThemeData(
        style: TextButton.styleFrom(minimumSize: minTarget),
      ),
      inputDecorationTheme: InputDecorationTheme(
        border: OutlineInputBorder(borderRadius: radius),
      ),
      cardTheme: CardThemeData(
        elevation: 0,
        color: scheme.surfaceContainerLow,
        shape: RoundedRectangleBorder(borderRadius: radius),
      ),
      listTileTheme: const ListTileThemeData(
        contentPadding: EdgeInsets.symmetric(horizontal: RelaySpacing.lg),
      ),
      navigationBarTheme: const NavigationBarThemeData(
        labelBehavior: NavigationDestinationLabelBehavior.alwaysShow,
      ),
      snackBarTheme: SnackBarThemeData(
        behavior: SnackBarBehavior.floating,
        shape: RoundedRectangleBorder(borderRadius: radius),
      ),
      floatingActionButtonTheme: FloatingActionButtonThemeData(
        elevation: 1,
        highlightElevation: 2,
        shape: RoundedRectangleBorder(
          borderRadius: BorderRadius.circular(RelayRadius.large),
        ),
      ),
      dialogTheme: DialogThemeData(
        shape: RoundedRectangleBorder(
          borderRadius: BorderRadius.circular(RelayRadius.large),
        ),
      ),
      scaffoldBackgroundColor: scheme.surface,
      appBarTheme: AppBarTheme(
        backgroundColor: scheme.surface,
        foregroundColor: scheme.onSurface,
        surfaceTintColor: Colors.transparent,
        elevation: 0,
      ),
    );
  }
}
