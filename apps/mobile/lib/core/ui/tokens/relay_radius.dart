/// Corner-radius tokens of "Baton" (`design/10` §5, UID-002).
abstract final class RelayRadius {
  /// The sender-side bottom corner of the bubble that ends a group.
  static const double baton = 6;

  /// Sender-side corners that face the next bubble of the same group.
  static const double joined = 8;

  /// Chips, date chips, small cards and snackbars.
  static const double sm = 12;

  /// Text fields, code boxes, cards and banners.
  static const double md = 16;

  /// Message bubble corners.
  static const double bubble = 20;

  /// Bottom sheets (top corners), dialogs and the hero roundel.
  static const double lg = 24;

  /// Buttons, FAB, badges and the search field: fully rounded.
  static const double pill = 999;

  /// G2 names, kept until the G2 components move to the Baton tokens.
  static const double medium = sm;
  static const double large = bubble;
}
