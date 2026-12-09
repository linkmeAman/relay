import 'dart:math';

import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:relay/core/ui/tokens/relay_colors.dart';
import 'package:relay/core/ui/tokens/relay_semantic_colors.dart';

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

  for (final (brightness, scheme, semantic) in [
    ('light', RelayColors.light, RelayColors.lightSemantic),
    ('dark', RelayColors.dark, RelayColors.darkSemantic),
  ]) {
    group('$brightness theme, every design/10 §2 pair', () {
      for (final (name, foreground, background, minimum) in _designPairs(
        scheme,
        semantic,
      )) {
        test('$name meets ${minimum.toStringAsFixed(1)}:1', () {
          final ratio = contrastOf(foreground, background);
          expect(
            ratio,
            greaterThanOrEqualTo(minimum),
            reason: '$name is ${ratio.toStringAsFixed(2)}:1',
          );
        });
      }
    });
  }
}

/// WCAG 2.2 AA minimums (UID-007).
const double _text = 4.5;
const double _ui = 3;

/// Every text and UI pair of `design/10` §2: the ColorScheme roles, the
/// semantic extension, the six avatar pairs and the brand splash.
List<(String, Color, Color, double)> _designPairs(
  ColorScheme scheme,
  RelaySemanticColors semantic,
) {
  final surfaces = <String, Color>{
    'surface': scheme.surface,
    'surfaceContainerLowest': scheme.surfaceContainerLowest,
    'surfaceContainerLow': scheme.surfaceContainerLow,
    'surfaceContainer': scheme.surfaceContainer,
    'surfaceContainerHigh': scheme.surfaceContainerHigh,
    'surfaceContainerHighest': scheme.surfaceContainerHighest,
  };
  return [
    ('onPrimary / primary', scheme.onPrimary, scheme.primary, _text),
    (
      'onPrimaryContainer / primaryContainer',
      scheme.onPrimaryContainer,
      scheme.primaryContainer,
      _text,
    ),
    ('onSecondary / secondary', scheme.onSecondary, scheme.secondary, _text),
    (
      'onSecondaryContainer / secondaryContainer',
      scheme.onSecondaryContainer,
      scheme.secondaryContainer,
      _text,
    ),
    ('onTertiary / tertiary', scheme.onTertiary, scheme.tertiary, _text),
    (
      'onTertiaryContainer / tertiaryContainer',
      scheme.onTertiaryContainer,
      scheme.tertiaryContainer,
      _text,
    ),
    ('onError / error', scheme.onError, scheme.error, _text),
    (
      'onErrorContainer / errorContainer',
      scheme.onErrorContainer,
      scheme.errorContainer,
      _text,
    ),
    for (final MapEntry(key: name, value: surface) in surfaces.entries) ...[
      ('onSurface / $name', scheme.onSurface, surface, _text),
      ('onSurfaceVariant / $name', scheme.onSurfaceVariant, surface, _text),
      ('outline / $name', scheme.outline, surface, _ui),
    ],
    ('primary text / surface', scheme.primary, scheme.surface, _text),
    ('secondary link / surface', scheme.secondary, scheme.surface, _text),
    ('tertiary text / surface', scheme.tertiary, scheme.surface, _text),
    ('error text / surface', scheme.error, scheme.surface, _text),
    (
      'error text / surfaceContainerLowest',
      scheme.error,
      scheme.surfaceContainerLowest,
      _text,
    ),
    (
      'onInverseSurface / inverseSurface',
      scheme.onInverseSurface,
      scheme.inverseSurface,
      _text,
    ),
    (
      'inversePrimary action / inverseSurface',
      scheme.inversePrimary,
      scheme.inverseSurface,
      _text,
    ),
    ('success / surface', semantic.success, scheme.surface, _text),
    (
      'onSuccessContainer / successContainer',
      semantic.onSuccessContainer,
      semantic.successContainer,
      _text,
    ),
    ('warning / surface', semantic.warning, scheme.surface, _text),
    (
      'onBubbleOutgoing / bubbleOutgoing',
      semantic.onBubbleOutgoing,
      semantic.bubbleOutgoing,
      _text,
    ),
    (
      'bubbleOutgoingMeta / bubbleOutgoing',
      semantic.bubbleOutgoingMeta,
      semantic.bubbleOutgoing,
      _text,
    ),
    (
      'onBubbleIncoming / bubbleIncoming',
      semantic.onBubbleIncoming,
      semantic.bubbleIncoming,
      _text,
    ),
    (
      'bubbleIncomingMeta / bubbleIncoming',
      semantic.bubbleIncomingMeta,
      semantic.bubbleIncoming,
      _text,
    ),
    (
      'onBubbleFailed / bubbleFailed',
      semantic.onBubbleFailed,
      semantic.bubbleFailed,
      _text,
    ),
    (
      'onUnreadBadge / unreadBadge',
      semantic.onUnreadBadge,
      semantic.unreadBadge,
      _text,
    ),
    for (final (index, (background, foreground))
        in semantic.avatarPalette.indexed)
      ('avatar $index initials', foreground, background, _text),
    (
      'brandGlyphOnSplash / brandSplash',
      semantic.brandGlyphOnSplash,
      semantic.brandSplash,
      _ui,
    ),
  ];
}
