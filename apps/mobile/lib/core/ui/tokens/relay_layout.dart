/// Size limits shared by screens (`design/10` §4; spacing lives in
/// `relay_spacing.dart`).
abstract final class RelayLayout {
  /// Floating navigation becomes docked beyond these viewport limits.
  static const double navDockWidth = 340;
  static const double navDockHeight = 640;
  static const double navDockTextScale = 1.3;

  /// From this text scale on, parts stand below each other. Android's own
  /// setting for 130% arrives as a hair under 1.3, so the limit is below it.
  static const double stackTextScale = 1.29;

  /// Widest auth and You-hub content column.
  static const double formWidth = 440;

  /// Widest chat list and conversation column.
  static const double listWidth = 640;

  /// A bubble takes at most this fraction of the available width…
  static const double bubbleMaxFraction = 0.78;

  /// …and never more than this on wide screens (UID-027).
  static const double maxBubbleWidth = 480;

  /// Below this height an empty state uses the compact illustration.
  static const double compactHeight = 560;

  /// The G2 content width, kept until P3–P5 move screens to [formWidth] or
  /// [listWidth].
  static const double maxContentWidth = 480;
}
