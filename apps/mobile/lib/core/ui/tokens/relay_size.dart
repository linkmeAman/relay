/// Component size tokens (`design/10` §4, `design/11`, UID-002, UID-008).
abstract final class RelaySize {
  /// Minimum touch target for every interactive control (UID-008).
  static const double touch = 48;

  /// Regular and large (auth hero) button heights.
  static const double buttonRegular = 48;
  static const double buttonLarge = 56;

  /// Unread badge minimum height and width.
  static const double badge = 20;

  /// Floating navigation minimum height and settings icon tile size.
  static const double navigationBar = 64;

  /// Inner navigation item minimum height.
  static const double navigationItem = 52;
  static const double settingsIconTile = 34;

  /// FAB height.
  static const double fab = 56;

  /// Icon sizes: default, dense, and status ticks inside bubbles.
  static const double icon = 24;
  static const double iconDense = 20;
  static const double iconStatus = 16;

  /// Button loading spinner.
  static const double spinner = 18;

  /// Text field and code box minimum height; code box width.
  static const double field = 56;
  static const double codeBoxWidth = 48;

  /// Height of three lines of error text (`bodySmall`), the longest a field
  /// shows on a small phone at 200% text; scale it with the text.
  static const double fieldErrorText = 48;

  /// Chat row minimum height; settings row heights.
  static const double chatRow = 76;
  static const double settingsRow = 56;
  static const double settingsRowWithSubtitle = 72;

  /// App bar heights: regular and large (M3 medium top app bar).
  static const double appBar = 56;
  static const double appBarLarge = 112;

  /// Connection banner minimum height.
  static const double connectionBanner = 32;

  /// Step progress segment height; sheet drag handle.
  static const double stepSegment = 4;
  static const double handleWidth = 32;
  static const double handleHeight = 4;

  /// Illustration sizes: regular and compact.
  static const double illustration = 160;
  static const double illustrationCompact = 96;

  /// Campfire board: the edge of a camp, and the line between its squares.
  static const double campEdge = 4;
  static const double campLine = 1;
}

/// Allowed avatar diameters (`design/11` §5).
abstract final class RelayAvatarSize {
  static const double sm = 32;
  static const double md = 40;
  static const double lg = 48;
  static const double xl = 56;
  static const double hero = 96;

  static const List<double> all = [sm, md, lg, xl, hero];
}
