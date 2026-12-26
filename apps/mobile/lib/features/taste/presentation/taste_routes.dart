/// Names and paths of the Memes routes (UIA-031). The router in `app/` builds
/// them, and only when the Memes build switch is on (ADR-066).
abstract final class TasteRoutes {
  static const String hubName = 'memes';
  static const String joinName = 'memesJoin';
  static const String deckName = 'memesDeck';
  static const String yoursName = 'memesYours';
  static const String introductionName = 'memesIntroduction';
  static const String settingsName = 'memesSettings';
  static const String profileName = 'memesProfile';

  static const String hub = '/memes';

  // Below [hub], and [profileSegment] below the settings.
  static const String joinSegment = 'join';
  static const String deckSegment = 'cards';
  static const String yoursSegment = 'yours';
  static const String introductionSegment = 'introduction';
  static const String settingsSegment = 'settings';
  static const String profileSegment = 'profile';
}
