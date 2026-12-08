import 'dart:math';

import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:relay/core/ui/tokens/relay_colors.dart';

/// WCAG 2.2 relative luminance of a colour.
double luminanceOf(Color color) {
  double channel(double value) {
    return value <= 0.03928
        ? value / 12.92
        : pow((value + 0.055) / 1.055, 2.4).toDouble();
  }

  return 0.2126 * channel(color.r) +
      0.7152 * channel(color.g) +
      0.0722 * channel(color.b);
}

/// WCAG 2.2 contrast ratio between two opaque colours.
double contrastOf(Color foreground, Color background) {
  final a = luminanceOf(foreground);
  final b = luminanceOf(background);
  final lighter = max(a, b);
  final darker = min(a, b);
  return (lighter + 0.05) / (darker + 0.05);
}

void main() {
  for (final (brightness, scheme, semantic) in [
    ('light', RelayColors.light, RelayColors.lightSemantic),
    ('dark', RelayColors.dark, RelayColors.darkSemantic),
  ]) {
    group('$brightness theme', () {
      final bodyPairs = <String, (Color, Color)>{
        'onSurface / surface': (scheme.onSurface, scheme.surface),
        'onSurfaceVariant / surface': (scheme.onSurfaceVariant, scheme.surface),
        'onSurfaceVariant / surfaceContainerHigh': (
          scheme.onSurfaceVariant,
          scheme.surfaceContainerHigh,
        ),
        'onPrimary / primary': (scheme.onPrimary, scheme.primary),
        'onPrimaryContainer / primaryContainer': (
          scheme.onPrimaryContainer,
          scheme.primaryContainer,
        ),
        'onSecondaryContainer / secondaryContainer': (
          scheme.onSecondaryContainer,
          scheme.secondaryContainer,
        ),
        'onTertiaryContainer / tertiaryContainer': (
          scheme.onTertiaryContainer,
          scheme.tertiaryContainer,
        ),
        'onErrorContainer / errorContainer': (
          scheme.onErrorContainer,
          scheme.errorContainer,
        ),
        'onError / surface': (scheme.error, scheme.surface),
        'onBubbleOutgoing / bubbleOutgoing': (
          semantic.onBubbleOutgoing,
          semantic.bubbleOutgoing,
        ),
        'onBubbleIncoming / bubbleIncoming': (
          semantic.onBubbleIncoming,
          semantic.bubbleIncoming,
        ),
        'success / surface': (semantic.success, scheme.surface),
        'warning / surface': (semantic.warning, scheme.surface),
        'success / surfaceContainerHighest': (
          semantic.success,
          scheme.surfaceContainerHighest,
        ),
        'warning / surfaceContainerHighest': (
          semantic.warning,
          scheme.surfaceContainerHighest,
        ),
      };

      bodyPairs.forEach((name, pair) {
        test('$name meets 4.5:1 for body text', () {
          final ratio = contrastOf(pair.$1, pair.$2);
          expect(
            ratio,
            greaterThanOrEqualTo(4.5),
            reason: '$name is ${ratio.toStringAsFixed(2)}:1',
          );
        });
      });

      test('primary / surface meets 3:1 for icons and controls', () {
        final ratio = contrastOf(scheme.primary, scheme.surface);
        expect(
          ratio,
          greaterThanOrEqualTo(3),
          reason: 'primary on surface is ${ratio.toStringAsFixed(2)}:1',
        );
      });

      test('error / surface meets 3:1 for error outlines', () {
        final ratio = contrastOf(scheme.error, scheme.surface);
        expect(
          ratio,
          greaterThanOrEqualTo(3),
          reason: 'error on surface is ${ratio.toStringAsFixed(2)}:1',
        );
      });
    });
  }
}
