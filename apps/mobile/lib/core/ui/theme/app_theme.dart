import 'package:flutter/services.dart';
import 'package:material_ui/material_ui.dart';

import '../tokens/relay_colors.dart';
import '../tokens/relay_radius.dart';
import '../tokens/relay_semantic_colors.dart';
import '../tokens/relay_size.dart';
import '../tokens/relay_spacing.dart';
import '../tokens/relay_typography.dart';
import 'relay_look.dart';

/// Material themes for the available looks.
abstract final class AppTheme {
  static ThemeData forLook(RelayLook look) => switch (look) {
    RelayLook.fresh => _build(RelayColors.fresh, RelayColors.freshSemantic),
    RelayLook.sunset => _build(RelayColors.sunset, RelayColors.sunsetSemantic),
    RelayLook.pop => _build(RelayColors.pop, RelayColors.popSemantic),
  };

  static SystemUiOverlayStyle overlayFor(ColorScheme scheme) {
    final dark = scheme.brightness == Brightness.dark;
    return SystemUiOverlayStyle(
      statusBarColor: Colors.transparent,
      systemNavigationBarColor: scheme.surface,
      statusBarIconBrightness: dark ? Brightness.light : Brightness.dark,
      statusBarBrightness: dark ? Brightness.dark : Brightness.light,
      systemNavigationBarIconBrightness: dark
          ? Brightness.light
          : Brightness.dark,
      // Let the page colour show behind the bars instead of an Android scrim.
      systemStatusBarContrastEnforced: false,
      systemNavigationBarContrastEnforced: false,
    );
  }

  static ThemeData _build(ColorScheme scheme, RelaySemanticColors semantic) {
    final textTheme = RelayTypography.textTheme().apply(
      bodyColor: scheme.onSurface,
      displayColor: scheme.onSurface,
    );
    const pill = StadiumBorder();
    final fieldRadius = BorderRadius.circular(RelayRadius.md);
    OutlineInputBorder fieldBorder(Color color, double width) {
      return OutlineInputBorder(
        borderRadius: fieldRadius,
        borderSide: BorderSide(color: color, width: width),
      );
    }

    const buttonPadding = EdgeInsets.symmetric(horizontal: RelaySpacing.xl);
    const buttonMinimum = Size(RelaySize.touch, RelaySize.buttonRegular);

    return ThemeData(
      useMaterial3: true,
      colorScheme: scheme,
      fontFamily: RelayTypography.text,
      textTheme: textTheme,
      visualDensity: VisualDensity.standard,
      scaffoldBackgroundColor: scheme.surface,
      extensions: [semantic],
      // Drill-down is the platform default (`design/10` §9): Android
      // predictive back; iOS keeps material_ui's Cupertino builder (the
      // package is only a transitive dependency, so it is not imported).
      pageTransitionsTheme: PageTransitionsTheme(
        builders: {
          ...const PageTransitionsTheme().builders,
          TargetPlatform.android: const PredictiveBackPageTransitionsBuilder(),
        },
      ),
      filledButtonTheme: FilledButtonThemeData(
        style: FilledButton.styleFrom(
          minimumSize: buttonMinimum,
          padding: buttonPadding,
          shape: pill,
          textStyle: RelayTypography.labelLarge,
        ),
      ),
      outlinedButtonTheme: OutlinedButtonThemeData(
        style: OutlinedButton.styleFrom(
          minimumSize: buttonMinimum,
          padding: buttonPadding,
          shape: pill,
          foregroundColor: scheme.onSurface,
          side: BorderSide(color: scheme.outline),
          textStyle: RelayTypography.labelLarge,
        ),
      ),
      textButtonTheme: TextButtonThemeData(
        style: TextButton.styleFrom(
          minimumSize: buttonMinimum,
          padding: buttonPadding,
          shape: pill,
          foregroundColor: scheme.primary,
          textStyle: RelayTypography.labelLarge,
        ),
      ),
      iconButtonTheme: IconButtonThemeData(
        style: IconButton.styleFrom(
          minimumSize: const Size.square(RelaySize.touch),
          foregroundColor: scheme.onSurfaceVariant,
        ),
      ),
      inputDecorationTheme: InputDecorationThemeData(
        filled: true,
        fillColor: scheme.surfaceContainerLowest,
        constraints: const BoxConstraints(minHeight: RelaySize.field),
        contentPadding: const EdgeInsets.symmetric(
          horizontal: RelaySpacing.lg,
          vertical: RelaySpacing.md,
        ),
        border: fieldBorder(scheme.outline, 1),
        enabledBorder: fieldBorder(scheme.outline, 1),
        disabledBorder: fieldBorder(scheme.outlineVariant, 1),
        focusedBorder: fieldBorder(scheme.primary, 2),
        errorBorder: fieldBorder(scheme.error, 2),
        focusedErrorBorder: fieldBorder(scheme.error, 2),
        labelStyle: RelayTypography.bodyLarge.copyWith(
          color: scheme.onSurfaceVariant,
        ),
        hintStyle: RelayTypography.bodyLarge.copyWith(
          color: scheme.onSurfaceVariant,
        ),
        helperStyle: RelayTypography.bodySmall.copyWith(
          color: scheme.onSurfaceVariant,
        ),
      ),
      cardTheme: CardThemeData(
        elevation: 0,
        margin: EdgeInsets.zero,
        color: scheme.surfaceContainerLow,
        shape: RoundedRectangleBorder(
          borderRadius: BorderRadius.circular(RelayRadius.md),
        ),
      ),
      dialogTheme: DialogThemeData(
        backgroundColor: scheme.surfaceContainerHigh,
        titleTextStyle: textTheme.headlineSmall,
        contentTextStyle: textTheme.bodyLarge?.copyWith(
          color: scheme.onSurfaceVariant,
        ),
        shape: RoundedRectangleBorder(
          borderRadius: BorderRadius.circular(RelayRadius.lg),
        ),
      ),
      bottomSheetTheme: BottomSheetThemeData(
        backgroundColor: scheme.surfaceContainerHigh,
        modalBackgroundColor: scheme.surfaceContainerHigh,
        showDragHandle: true,
        dragHandleColor: scheme.outline,
        dragHandleSize: const Size(
          RelaySize.handleWidth,
          RelaySize.handleHeight,
        ),
        shape: const RoundedRectangleBorder(
          borderRadius: BorderRadius.vertical(
            top: Radius.circular(RelayRadius.lg),
          ),
        ),
      ),
      snackBarTheme: SnackBarThemeData(
        behavior: SnackBarBehavior.floating,
        backgroundColor: scheme.inverseSurface,
        contentTextStyle: textTheme.bodyMedium?.copyWith(
          color: scheme.onInverseSurface,
        ),
        actionTextColor: scheme.inversePrimary,
        shape: RoundedRectangleBorder(
          borderRadius: BorderRadius.circular(RelayRadius.sm),
        ),
      ),
      floatingActionButtonTheme: FloatingActionButtonThemeData(
        backgroundColor: scheme.primary,
        foregroundColor: scheme.onPrimary,
        // M3 elevation level 3: the only shadow besides the snackbar.
        elevation: 6,
        focusElevation: 6,
        hoverElevation: 8,
        highlightElevation: 6,
        shape: pill,
        extendedTextStyle: RelayTypography.labelLarge,
        extendedPadding: const EdgeInsets.symmetric(
          horizontal: RelaySpacing.xl,
        ),
        extendedSizeConstraints: const BoxConstraints(
          minHeight: RelaySize.fab,
          minWidth: RelaySize.fab,
        ),
      ),
      appBarTheme: AppBarTheme(
        systemOverlayStyle: overlayFor(scheme),
        backgroundColor: scheme.surface,
        foregroundColor: scheme.onSurface,
        surfaceTintColor: Colors.transparent,
        elevation: 0,
        scrolledUnderElevation: 0,
        centerTitle: false,
        titleTextStyle: textTheme.titleLarge,
      ),
      listTileTheme: ListTileThemeData(
        contentPadding: const EdgeInsets.symmetric(horizontal: RelaySpacing.lg),
        minTileHeight: RelaySize.settingsRow,
        iconColor: scheme.onSurfaceVariant,
        titleTextStyle: textTheme.bodyLarge,
        subtitleTextStyle: textTheme.bodyMedium?.copyWith(
          color: scheme.onSurfaceVariant,
        ),
      ),
      dividerTheme: DividerThemeData(
        color: scheme.outlineVariant,
        thickness: 1,
        space: 1,
      ),
      progressIndicatorTheme: ProgressIndicatorThemeData(color: scheme.primary),
    );
  }
}
