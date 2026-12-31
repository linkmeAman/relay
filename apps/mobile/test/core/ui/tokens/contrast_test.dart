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
    ('fresh', RelayColors.fresh, RelayColors.freshSemantic),
    ('pop', RelayColors.pop, RelayColors.popSemantic),
    ('sunset', RelayColors.sunset, RelayColors.sunsetSemantic),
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
  test('every look has a colour of its own for each of eight camps', () {
    for (final semantic in [
      RelayColors.freshSemantic,
      RelayColors.popSemantic,
      RelayColors.sunsetSemantic,
    ]) {
      expect(semantic.campPalette.toSet(), hasLength(8));
    }
  });
  test('Sunset area blend has text contrast throughout', () {
    final area = RelayColors.sunsetSemantic.areaChats;
    for (var i = 0; i <= 20; i++) {
      expect(
        contrastOf(area.on, Color.lerp(area.fill, area.fillEnd, i / 20)!),
        greaterThanOrEqualTo(4.5),
      );
    }
  });
}

/// WCAG 2.2 AA minimums (UID-007).
const double _ui = 3;

/// Every text and UI pair of `design/10` §2: the ColorScheme roles, the
/// semantic extension, the six avatar pairs and the brand splash.
List<(String, Color, Color, double)> _designPairs(
  ColorScheme scheme,
  RelaySemanticColors semantic,
) {
  return [
    ('onPrimary / primary', scheme.onPrimary, scheme.primary, 4.5),
    (
      'onPrimaryContainer / primaryContainer',
      scheme.onPrimaryContainer,
      scheme.primaryContainer,
      4.5,
    ),
    ('onSecondary / secondary', scheme.onSecondary, scheme.secondary, 4.5),
    (
      'onSecondaryContainer / secondaryContainer',
      scheme.onSecondaryContainer,
      scheme.secondaryContainer,
      4.5,
    ),
    ('onTertiary / tertiary', scheme.onTertiary, scheme.tertiary, 4.5),
    (
      'onTertiaryContainer / tertiaryContainer',
      scheme.onTertiaryContainer,
      scheme.tertiaryContainer,
      4.5,
    ),
    ('onError / error', scheme.onError, scheme.error, 4.5),
    (
      'onErrorContainer / errorContainer',
      scheme.onErrorContainer,
      scheme.errorContainer,
      4.5,
    ),
    (
      'onInverseSurface / inverseSurface',
      scheme.onInverseSurface,
      scheme.inverseSurface,
      4.5,
    ),
    (
      'inversePrimary / inverseSurface',
      scheme.inversePrimary,
      scheme.inverseSurface,
      4.5,
    ),
    (
      'onSuccessContainer / successContainer',
      semantic.onSuccessContainer,
      semantic.successContainer,
      4.5,
    ),
    (
      'onBubbleOutgoing / bubbleOutgoing',
      semantic.onBubbleOutgoing,
      semantic.bubbleOutgoing,
      4.5,
    ),
    (
      'bubbleOutgoingMeta / bubbleOutgoing',
      semantic.bubbleOutgoingMeta,
      semantic.bubbleOutgoing,
      4.5,
    ),
    (
      'onBubbleIncoming / bubbleIncoming',
      semantic.onBubbleIncoming,
      semantic.bubbleIncoming,
      4.5,
    ),
    (
      'bubbleIncomingMeta / bubbleIncoming',
      semantic.bubbleIncomingMeta,
      semantic.bubbleIncoming,
      4.5,
    ),
    (
      'onBubbleFailed / bubbleFailed',
      semantic.onBubbleFailed,
      semantic.bubbleFailed,
      4.5,
    ),
    (
      'onUnreadBadge / unreadBadge',
      semantic.onUnreadBadge,
      semantic.unreadBadge,
      4.5,
    ),
    (
      'avatar1.foreground / avatar1.background',
      semantic.avatarPalette[0].$2,
      semantic.avatarPalette[0].$1,
      4.5,
    ),
    (
      'avatar2.foreground / avatar2.background',
      semantic.avatarPalette[1].$2,
      semantic.avatarPalette[1].$1,
      4.5,
    ),
    (
      'avatar3.foreground / avatar3.background',
      semantic.avatarPalette[2].$2,
      semantic.avatarPalette[2].$1,
      4.5,
    ),
    (
      'avatar4.foreground / avatar4.background',
      semantic.avatarPalette[3].$2,
      semantic.avatarPalette[3].$1,
      4.5,
    ),
    (
      'avatar5.foreground / avatar5.background',
      semantic.avatarPalette[4].$2,
      semantic.avatarPalette[4].$1,
      4.5,
    ),
    (
      'avatar6.foreground / avatar6.background',
      semantic.avatarPalette[5].$2,
      semantic.avatarPalette[5].$1,
      4.5,
    ),
    ('onSurface / surface', scheme.onSurface, scheme.surface, 4.5),
    (
      'onSurfaceVariant / surface',
      scheme.onSurfaceVariant,
      scheme.surface,
      4.5,
    ),
    ('primary / surface', scheme.primary, scheme.surface, 4.5),
    ('secondary / surface', scheme.secondary, scheme.surface, 4.5),
    ('tertiary / surface', scheme.tertiary, scheme.surface, 4.5),
    ('error / surface', scheme.error, scheme.surface, 4.5),
    ('success / surface', semantic.success, scheme.surface, 4.5),
    ('warning / surface', semantic.warning, scheme.surface, 4.5),
    ('outline / surface', scheme.outline, scheme.surface, 3),
    ('focusRing / surface', semantic.focusRing, scheme.surface, 3),
    (
      'onSurface / surfaceContainerLowest',
      scheme.onSurface,
      scheme.surfaceContainerLowest,
      4.5,
    ),
    (
      'onSurfaceVariant / surfaceContainerLowest',
      scheme.onSurfaceVariant,
      scheme.surfaceContainerLowest,
      4.5,
    ),
    (
      'primary / surfaceContainerLowest',
      scheme.primary,
      scheme.surfaceContainerLowest,
      4.5,
    ),
    (
      'secondary / surfaceContainerLowest',
      scheme.secondary,
      scheme.surfaceContainerLowest,
      4.5,
    ),
    (
      'tertiary / surfaceContainerLowest',
      scheme.tertiary,
      scheme.surfaceContainerLowest,
      4.5,
    ),
    (
      'error / surfaceContainerLowest',
      scheme.error,
      scheme.surfaceContainerLowest,
      4.5,
    ),
    (
      'success / surfaceContainerLowest',
      semantic.success,
      scheme.surfaceContainerLowest,
      4.5,
    ),
    (
      'warning / surfaceContainerLowest',
      semantic.warning,
      scheme.surfaceContainerLowest,
      4.5,
    ),
    (
      'outline / surfaceContainerLowest',
      scheme.outline,
      scheme.surfaceContainerLowest,
      3,
    ),
    (
      'focusRing / surfaceContainerLowest',
      semantic.focusRing,
      scheme.surfaceContainerLowest,
      3,
    ),
    (
      'onSurface / surfaceContainerLow',
      scheme.onSurface,
      scheme.surfaceContainerLow,
      4.5,
    ),
    (
      'onSurfaceVariant / surfaceContainerLow',
      scheme.onSurfaceVariant,
      scheme.surfaceContainerLow,
      4.5,
    ),
    (
      'primary / surfaceContainerLow',
      scheme.primary,
      scheme.surfaceContainerLow,
      4.5,
    ),
    (
      'secondary / surfaceContainerLow',
      scheme.secondary,
      scheme.surfaceContainerLow,
      4.5,
    ),
    (
      'tertiary / surfaceContainerLow',
      scheme.tertiary,
      scheme.surfaceContainerLow,
      4.5,
    ),
    (
      'error / surfaceContainerLow',
      scheme.error,
      scheme.surfaceContainerLow,
      4.5,
    ),
    (
      'success / surfaceContainerLow',
      semantic.success,
      scheme.surfaceContainerLow,
      4.5,
    ),
    (
      'warning / surfaceContainerLow',
      semantic.warning,
      scheme.surfaceContainerLow,
      4.5,
    ),
    (
      'outline / surfaceContainerLow',
      scheme.outline,
      scheme.surfaceContainerLow,
      3,
    ),
    (
      'focusRing / surfaceContainerLow',
      semantic.focusRing,
      scheme.surfaceContainerLow,
      3,
    ),
    (
      'onSurface / surfaceContainer',
      scheme.onSurface,
      scheme.surfaceContainer,
      4.5,
    ),
    (
      'onSurfaceVariant / surfaceContainer',
      scheme.onSurfaceVariant,
      scheme.surfaceContainer,
      4.5,
    ),
    (
      'primary / surfaceContainer',
      scheme.primary,
      scheme.surfaceContainer,
      4.5,
    ),
    (
      'secondary / surfaceContainer',
      scheme.secondary,
      scheme.surfaceContainer,
      4.5,
    ),
    (
      'tertiary / surfaceContainer',
      scheme.tertiary,
      scheme.surfaceContainer,
      4.5,
    ),
    ('error / surfaceContainer', scheme.error, scheme.surfaceContainer, 4.5),
    (
      'success / surfaceContainer',
      semantic.success,
      scheme.surfaceContainer,
      4.5,
    ),
    (
      'warning / surfaceContainer',
      semantic.warning,
      scheme.surfaceContainer,
      4.5,
    ),
    ('outline / surfaceContainer', scheme.outline, scheme.surfaceContainer, 3),
    (
      'focusRing / surfaceContainer',
      semantic.focusRing,
      scheme.surfaceContainer,
      3,
    ),
    (
      'onSurface / surfaceContainerHigh',
      scheme.onSurface,
      scheme.surfaceContainerHigh,
      4.5,
    ),
    (
      'onSurfaceVariant / surfaceContainerHigh',
      scheme.onSurfaceVariant,
      scheme.surfaceContainerHigh,
      4.5,
    ),
    (
      'primary / surfaceContainerHigh',
      scheme.primary,
      scheme.surfaceContainerHigh,
      4.5,
    ),
    (
      'secondary / surfaceContainerHigh',
      scheme.secondary,
      scheme.surfaceContainerHigh,
      4.5,
    ),
    (
      'tertiary / surfaceContainerHigh',
      scheme.tertiary,
      scheme.surfaceContainerHigh,
      4.5,
    ),
    (
      'error / surfaceContainerHigh',
      scheme.error,
      scheme.surfaceContainerHigh,
      4.5,
    ),
    (
      'success / surfaceContainerHigh',
      semantic.success,
      scheme.surfaceContainerHigh,
      4.5,
    ),
    (
      'warning / surfaceContainerHigh',
      semantic.warning,
      scheme.surfaceContainerHigh,
      4.5,
    ),
    (
      'outline / surfaceContainerHigh',
      scheme.outline,
      scheme.surfaceContainerHigh,
      3,
    ),
    (
      'focusRing / surfaceContainerHigh',
      semantic.focusRing,
      scheme.surfaceContainerHigh,
      3,
    ),
    (
      'onSurface / surfaceContainerHighest',
      scheme.onSurface,
      scheme.surfaceContainerHighest,
      4.5,
    ),
    (
      'onSurfaceVariant / surfaceContainerHighest',
      scheme.onSurfaceVariant,
      scheme.surfaceContainerHighest,
      4.5,
    ),
    (
      'primary / surfaceContainerHighest',
      scheme.primary,
      scheme.surfaceContainerHighest,
      4.5,
    ),
    (
      'secondary / surfaceContainerHighest',
      scheme.secondary,
      scheme.surfaceContainerHighest,
      4.5,
    ),
    (
      'tertiary / surfaceContainerHighest',
      scheme.tertiary,
      scheme.surfaceContainerHighest,
      4.5,
    ),
    (
      'error / surfaceContainerHighest',
      scheme.error,
      scheme.surfaceContainerHighest,
      4.5,
    ),
    (
      'success / surfaceContainerHighest',
      semantic.success,
      scheme.surfaceContainerHighest,
      4.5,
    ),
    (
      'warning / surfaceContainerHighest',
      semantic.warning,
      scheme.surfaceContainerHighest,
      4.5,
    ),
    (
      'outline / surfaceContainerHighest',
      scheme.outline,
      scheme.surfaceContainerHighest,
      3,
    ),
    (
      'focusRing / surfaceContainerHighest',
      semantic.focusRing,
      scheme.surfaceContainerHighest,
      3,
    ),
    (
      'areaChats.on / areaChats.fill',
      semantic.areaChats.on,
      semantic.areaChats.fill,
      4.5,
    ),
    (
      'areaChats.on / areaChats.fillEnd',
      semantic.areaChats.on,
      semantic.areaChats.fillEnd,
      4.5,
    ),
    (
      'areaMemes.on / areaMemes.fill',
      semantic.areaMemes.on,
      semantic.areaMemes.fill,
      4.5,
    ),
    (
      'areaMemes.on / areaMemes.fillEnd',
      semantic.areaMemes.on,
      semantic.areaMemes.fillEnd,
      4.5,
    ),
    (
      'areaYou.on / areaYou.fill',
      semantic.areaYou.on,
      semantic.areaYou.fill,
      4.5,
    ),
    (
      'areaYou.on / areaYou.fillEnd',
      semantic.areaYou.on,
      semantic.areaYou.fillEnd,
      4.5,
    ),
    (
      'stepDone.on / stepDone.fill',
      semantic.stepDone.on,
      semantic.stepDone.fill,
      3,
    ),
    (
      'stepNow.on / stepNow.fill',
      semantic.stepNow.on,
      semantic.stepNow.fill,
      3,
    ),
    (
      'iconTile.on / iconTile.fill',
      semantic.iconTile.on,
      semantic.iconTile.fill,
      3,
    ),
    ('error / iconTile.fill', scheme.error, semantic.iconTile.fill, 3),
    ('primary / primaryContainer', scheme.primary, scheme.primaryContainer, 3),
    ('art.ink / art.paper', semantic.art.ink, semantic.art.paper, 3),
    (
      'brandGlyphOnSplash / brandSplash',
      semantic.brandGlyphOnSplash,
      semantic.brandSplash,
      3,
    ),
    ('error / bubbleFailed', scheme.error, semantic.bubbleFailed, 3),
    ('art.ink / art.fill1', semantic.art.ink, semantic.art.fill1, 3),
    ('art.ink / art.fill2', semantic.art.ink, semantic.art.fill2, 3),
    ('art.ink / art.fill3', semantic.art.ink, semantic.art.fill3, 3),
    ('campInk / surface', semantic.campInk, scheme.surface, _ui),
    (
      'campInk / surfaceContainerHigh',
      semantic.campInk,
      scheme.surfaceContainerHigh,
      _ui,
    ),
    // Edges, a cross, a fire, the mark of a mistake and the keyboard's place on
    // every camp.
    for (final (i, camp) in semantic.campPalette.indexed) ...[
      ('campInk / camp${i + 1}', semantic.campInk, camp, _ui),
      ('onSurfaceVariant / camp${i + 1}', scheme.onSurfaceVariant, camp, _ui),
      ('primary / camp${i + 1}', scheme.primary, camp, _ui),
      ('error / camp${i + 1}', scheme.error, camp, _ui),
      ('focusRing / camp${i + 1}', semantic.focusRing, camp, _ui),
    ],
    ('badge / bar ring', semantic.unreadBadge, scheme.surfaceContainerLow, _ui),
    (
      'meme face / filled icon',
      semantic.areaMemes.fill,
      semantic.areaMemes.on,
      3,
    ),
  ];
}
