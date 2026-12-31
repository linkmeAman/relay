/// Name and path of the one Campfire page (UIA-031). The router in `app/`
/// builds it above the bottom bar of the Memes build.
abstract final class CampfireRoutes {
  static const String name = 'campfire';
  static const String path = '/campfire/:$puzzleParam';
  static const String puzzleParam = 'puzzleId';
}
