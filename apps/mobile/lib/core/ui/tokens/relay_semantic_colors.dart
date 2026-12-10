import 'package:material_ui/material_ui.dart';

import 'relay_colors.dart';

/// A background and the color drawn on it, e.g. one avatar palette entry.
typedef RelayColorPair = (Color background, Color foreground);

/// Color roles beyond Material's [ColorScheme] (`design/10` §2.2, UID-002):
/// status, chat bubbles, unread badges, avatars and the brand splash. Every
/// text pair is checked against WCAG AA in the contrast test (UID-007).
class RelaySemanticColors extends ThemeExtension<RelaySemanticColors> {
  const RelaySemanticColors({
    required this.success,
    required this.successContainer,
    required this.onSuccessContainer,
    required this.warning,
    required this.bubbleOutgoing,
    required this.onBubbleOutgoing,
    required this.bubbleOutgoingMeta,
    required this.bubbleIncoming,
    required this.onBubbleIncoming,
    required this.bubbleIncomingMeta,
    required this.bubbleFailed,
    required this.onBubbleFailed,
    required this.unreadBadge,
    required this.onUnreadBadge,
    required this.avatarPalette,
    required this.brandSplash,
    required this.brandGlyphOnSplash,
  });

  /// The theme's extension, or the token set matching its brightness.
  static RelaySemanticColors of(BuildContext context) {
    final theme = Theme.of(context);
    return theme.extension<RelaySemanticColors>() ??
        (theme.brightness == Brightness.dark
            ? RelayColors.darkSemantic
            : RelayColors.lightSemantic);
  }

  /// Success text and icons on `surface`.
  final Color success;
  final Color successContainer;
  final Color onSuccessContainer;

  /// Warning text and icons (the same value as `tertiary`).
  final Color warning;

  /// Your own messages: solid ember, the brand's signature.
  final Color bubbleOutgoing;
  final Color onBubbleOutgoing;

  /// Time and ticks inside your own bubble.
  final Color bubbleOutgoingMeta;
  final Color bubbleIncoming;
  final Color onBubbleIncoming;
  final Color bubbleIncomingMeta;

  /// A failed outgoing message replaces the ember bubble with these.
  final Color bubbleFailed;
  final Color onBubbleFailed;
  final Color unreadBadge;
  final Color onUnreadBadge;

  /// Six avatar background/foreground pairs, picked by handle hash.
  final List<RelayColorPair> avatarPalette;

  /// Splash and boot background; must match the native splash (`design/16`).
  final Color brandSplash;
  final Color brandGlyphOnSplash;

  @override
  RelaySemanticColors copyWith({
    Color? success,
    Color? successContainer,
    Color? onSuccessContainer,
    Color? warning,
    Color? bubbleOutgoing,
    Color? onBubbleOutgoing,
    Color? bubbleOutgoingMeta,
    Color? bubbleIncoming,
    Color? onBubbleIncoming,
    Color? bubbleIncomingMeta,
    Color? bubbleFailed,
    Color? onBubbleFailed,
    Color? unreadBadge,
    Color? onUnreadBadge,
    List<RelayColorPair>? avatarPalette,
    Color? brandSplash,
    Color? brandGlyphOnSplash,
  }) {
    return RelaySemanticColors(
      success: success ?? this.success,
      successContainer: successContainer ?? this.successContainer,
      onSuccessContainer: onSuccessContainer ?? this.onSuccessContainer,
      warning: warning ?? this.warning,
      bubbleOutgoing: bubbleOutgoing ?? this.bubbleOutgoing,
      onBubbleOutgoing: onBubbleOutgoing ?? this.onBubbleOutgoing,
      bubbleOutgoingMeta: bubbleOutgoingMeta ?? this.bubbleOutgoingMeta,
      bubbleIncoming: bubbleIncoming ?? this.bubbleIncoming,
      onBubbleIncoming: onBubbleIncoming ?? this.onBubbleIncoming,
      bubbleIncomingMeta: bubbleIncomingMeta ?? this.bubbleIncomingMeta,
      bubbleFailed: bubbleFailed ?? this.bubbleFailed,
      onBubbleFailed: onBubbleFailed ?? this.onBubbleFailed,
      unreadBadge: unreadBadge ?? this.unreadBadge,
      onUnreadBadge: onUnreadBadge ?? this.onUnreadBadge,
      avatarPalette: avatarPalette ?? this.avatarPalette,
      brandSplash: brandSplash ?? this.brandSplash,
      brandGlyphOnSplash: brandGlyphOnSplash ?? this.brandGlyphOnSplash,
    );
  }

  @override
  RelaySemanticColors lerp(
    ThemeExtension<RelaySemanticColors>? other,
    double t,
  ) {
    if (other is! RelaySemanticColors) return this;
    Color mix(Color a, Color b) => Color.lerp(a, b, t)!;
    final palette = [
      for (var i = 0; i < avatarPalette.length; i++)
        i < other.avatarPalette.length
            ? (
                mix(avatarPalette[i].$1, other.avatarPalette[i].$1),
                mix(avatarPalette[i].$2, other.avatarPalette[i].$2),
              )
            : avatarPalette[i],
    ];
    return RelaySemanticColors(
      success: mix(success, other.success),
      successContainer: mix(successContainer, other.successContainer),
      onSuccessContainer: mix(onSuccessContainer, other.onSuccessContainer),
      warning: mix(warning, other.warning),
      bubbleOutgoing: mix(bubbleOutgoing, other.bubbleOutgoing),
      onBubbleOutgoing: mix(onBubbleOutgoing, other.onBubbleOutgoing),
      bubbleOutgoingMeta: mix(bubbleOutgoingMeta, other.bubbleOutgoingMeta),
      bubbleIncoming: mix(bubbleIncoming, other.bubbleIncoming),
      onBubbleIncoming: mix(onBubbleIncoming, other.onBubbleIncoming),
      bubbleIncomingMeta: mix(bubbleIncomingMeta, other.bubbleIncomingMeta),
      bubbleFailed: mix(bubbleFailed, other.bubbleFailed),
      onBubbleFailed: mix(onBubbleFailed, other.onBubbleFailed),
      unreadBadge: mix(unreadBadge, other.unreadBadge),
      onUnreadBadge: mix(onUnreadBadge, other.onUnreadBadge),
      avatarPalette: palette,
      brandSplash: mix(brandSplash, other.brandSplash),
      brandGlyphOnSplash: mix(brandGlyphOnSplash, other.brandGlyphOnSplash),
    );
  }
}
