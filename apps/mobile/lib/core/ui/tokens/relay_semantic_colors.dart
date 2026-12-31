import 'package:material_ui/material_ui.dart';

/// A background and the color drawn on it, e.g. one avatar palette entry.
typedef RelayColorPair = (Color background, Color foreground);

/// Colours for a navigation area and its hero.
class RelayAreaColors {
  const RelayAreaColors({
    required this.fill,
    required this.fillEnd,
    required this.on,
  });
  final Color fill;
  final Color fillEnd;
  final Color on;
  RelayAreaColors copyWith({Color? fill, Color? fillEnd, Color? on}) =>
      RelayAreaColors(
        fill: fill ?? this.fill,
        fillEnd: fillEnd ?? this.fillEnd,
        on: on ?? this.on,
      );
  RelayAreaColors lerp(RelayAreaColors other, double t) => RelayAreaColors(
    fill: Color.lerp(fill, other.fill, t)!,
    fillEnd: Color.lerp(fillEnd, other.fillEnd, t)!,
    on: Color.lerp(on, other.on, t)!,
  );
}

/// Fill and content colours for a role.
class RelayRolePair {
  const RelayRolePair({required this.fill, required this.on});
  final Color fill;
  final Color on;
  RelayRolePair copyWith({Color? fill, Color? on}) =>
      RelayRolePair(fill: fill ?? this.fill, on: on ?? this.on);
  RelayRolePair lerp(RelayRolePair other, double t) => RelayRolePair(
    fill: Color.lerp(fill, other.fill, t)!,
    on: Color.lerp(on, other.on, t)!,
  );
}

/// Colours used in illustrations.
class RelayArtColors {
  const RelayArtColors({
    required this.fill1,
    required this.fill2,
    required this.fill3,
    required this.ink,
    required this.paper,
  });
  final Color fill1;
  final Color fill2;
  final Color fill3;
  final Color ink;
  final Color paper;
  RelayArtColors copyWith({
    Color? fill1,
    Color? fill2,
    Color? fill3,
    Color? ink,
    Color? paper,
  }) => RelayArtColors(
    fill1: fill1 ?? this.fill1,
    fill2: fill2 ?? this.fill2,
    fill3: fill3 ?? this.fill3,
    ink: ink ?? this.ink,
    paper: paper ?? this.paper,
  );
  RelayArtColors lerp(RelayArtColors other, double t) => RelayArtColors(
    fill1: Color.lerp(fill1, other.fill1, t)!,
    fill2: Color.lerp(fill2, other.fill2, t)!,
    fill3: Color.lerp(fill3, other.fill3, t)!,
    ink: Color.lerp(ink, other.ink, t)!,
    paper: Color.lerp(paper, other.paper, t)!,
  );
}

/// Color roles beyond Material's [ColorScheme] (`design/10` §2.2, UID-002):
/// status, chat bubbles, unread badges, avatars and the brand splash. Every
/// text pair is checked against WCAG AA in the contrast test (UID-007).
class RelaySemanticColors extends ThemeExtension<RelaySemanticColors> {
  const RelaySemanticColors({
    required this.areaChats,
    required this.areaMemes,
    required this.areaYou,
    required this.stepDone,
    required this.stepNow,
    required this.iconTile,
    required this.cardBorder,
    required this.focusRing,
    required this.art,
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
    required this.campPalette,
    required this.campInk,
    required this.brandSplash,
    required this.brandGlyphOnSplash,
  });

  /// The semantic colours supplied by the app theme.
  static RelaySemanticColors of(BuildContext context) {
    final colors = Theme.of(context).extension<RelaySemanticColors>();
    assert(colors != null, 'RelaySemanticColors requires the app theme');
    return colors!;
  }

  /// Chats area.
  final RelayAreaColors areaChats;

  /// Memes area.
  final RelayAreaColors areaMemes;

  /// You area.
  final RelayAreaColors areaYou;

  /// Completed step.
  final RelayRolePair stepDone;

  /// Current step.
  final RelayRolePair stepNow;

  /// Row icon tile.
  final RelayRolePair iconTile;

  /// Decorative card edge.
  final Color cardBorder;

  /// Keyboard focus ring.
  final Color focusRing;

  /// Illustration colours.
  final RelayArtColors art;

  /// Success text and icons on `surface`.
  final Color success;
  final Color successContainer;
  final Color onSuccessContainer;

  /// Warning text and icons (the same value as `tertiary`).
  final Color warning;

  /// Your own messages.
  final Color bubbleOutgoing;
  final Color onBubbleOutgoing;

  /// Time and ticks inside your own bubble.
  final Color bubbleOutgoingMeta;
  final Color bubbleIncoming;
  final Color onBubbleIncoming;
  final Color bubbleIncomingMeta;

  /// Failed message colours.
  final Color bubbleFailed;
  final Color onBubbleFailed;
  final Color unreadBadge;
  final Color onUnreadBadge;

  /// Six avatar background/foreground pairs, picked by handle hash.
  final List<RelayColorPair> avatarPalette;

  /// Fills of the camps on a Campfire board, one for each of the most camps a
  /// board has. They only help to see a camp: its edge in [campInk] tells it.
  final List<Color> campPalette;

  /// Edges between camps and around the board.
  final Color campInk;

  /// Splash and boot background; must match the native splash (`design/16`).
  final Color brandSplash;
  final Color brandGlyphOnSplash;

  @override
  RelaySemanticColors copyWith({
    RelayAreaColors? areaChats,
    RelayAreaColors? areaMemes,
    RelayAreaColors? areaYou,
    RelayRolePair? stepDone,
    RelayRolePair? stepNow,
    RelayRolePair? iconTile,
    Color? cardBorder,
    Color? focusRing,
    RelayArtColors? art,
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
    List<Color>? campPalette,
    Color? campInk,
    Color? brandSplash,
    Color? brandGlyphOnSplash,
  }) {
    return RelaySemanticColors(
      areaChats: areaChats ?? this.areaChats,
      areaMemes: areaMemes ?? this.areaMemes,
      areaYou: areaYou ?? this.areaYou,
      stepDone: stepDone ?? this.stepDone,
      stepNow: stepNow ?? this.stepNow,
      iconTile: iconTile ?? this.iconTile,
      cardBorder: cardBorder ?? this.cardBorder,
      focusRing: focusRing ?? this.focusRing,
      art: art ?? this.art,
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
      campPalette: campPalette ?? this.campPalette,
      campInk: campInk ?? this.campInk,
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
      areaChats: areaChats.lerp(other.areaChats, t),
      areaMemes: areaMemes.lerp(other.areaMemes, t),
      areaYou: areaYou.lerp(other.areaYou, t),
      stepDone: stepDone.lerp(other.stepDone, t),
      stepNow: stepNow.lerp(other.stepNow, t),
      iconTile: iconTile.lerp(other.iconTile, t),
      cardBorder: mix(cardBorder, other.cardBorder),
      focusRing: mix(focusRing, other.focusRing),
      art: art.lerp(other.art, t),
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
      campPalette: [
        for (final (i, camp) in campPalette.indexed)
          i < other.campPalette.length ? mix(camp, other.campPalette[i]) : camp,
      ],
      campInk: mix(campInk, other.campInk),
      brandSplash: mix(brandSplash, other.brandSplash),
      brandGlyphOnSplash: mix(brandGlyphOnSplash, other.brandGlyphOnSplash),
    );
  }
}
