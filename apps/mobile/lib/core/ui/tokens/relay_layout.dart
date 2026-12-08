/// Size limits shared by screens (spacing lives in `relay_spacing.dart`).
abstract final class RelayLayout {
  /// Widest form or content column on large screens.
  static const double maxContentWidth = 480;

  /// Widest a chat bubble grows before text wraps (UID-027).
  static const double maxBubbleWidth = 320;
}
