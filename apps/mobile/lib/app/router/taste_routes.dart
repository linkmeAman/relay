import 'package:flutter/widgets.dart';
import 'package:go_router/go_router.dart';

import '../../features/taste/presentation/screens/introduction_screen.dart';
import '../../features/taste/presentation/screens/taste_deck_screen.dart';
import '../../features/taste/presentation/screens/taste_hub_screen.dart';
import '../../features/taste/presentation/screens/taste_join_screen.dart';
import '../../features/taste/presentation/screens/taste_profile_screen.dart';
import '../../features/taste/presentation/screens/taste_settings_screen.dart';
import '../../features/taste/presentation/screens/your_taste_screen.dart';
import '../../features/taste/presentation/taste_routes.dart';

/// The pages of the Memes area. Every other address in it leads to the first.
const Set<String> tastePaths = {
  TasteRoutes.hub,
  '${TasteRoutes.hub}/${TasteRoutes.joinSegment}',
  '${TasteRoutes.hub}/${TasteRoutes.deckSegment}',
  '${TasteRoutes.hub}/${TasteRoutes.yoursSegment}',
  '${TasteRoutes.hub}/${TasteRoutes.introductionSegment}',
  '${TasteRoutes.hub}/${TasteRoutes.settingsSegment}',
  '${TasteRoutes.hub}/${TasteRoutes.settingsSegment}'
      '/${TasteRoutes.profileSegment}',
};

/// Whether [path] belongs to the Memes area (`/memes` or `/memes/...`).
bool isTastePath(String path) =>
    path == TasteRoutes.hub || path.startsWith('${TasteRoutes.hub}/');

/// The `/memes` branch of the router when `RELAY_TASTE` is on (ADR-066). A page
/// that the person may not see shows what the first one shows.
GoRoute tasteRoute({
  required Page<void> Function(GoRouterState state, Widget child) page,
  required Widget Function() topBanner,
}) {
  GoRoute route(
    String path,
    String name,
    Widget Function(Widget topBanner) screen, [
    List<GoRoute> routes = const [],
  ]) => GoRoute(
    path: path,
    name: name,
    pageBuilder: (context, state) => page(state, screen(topBanner())),
    routes: routes,
  );
  return route(
    TasteRoutes.hub,
    TasteRoutes.hubName,
    (banner) => TasteHubScreen(topBanner: banner),
    [
      route(
        TasteRoutes.joinSegment,
        TasteRoutes.joinName,
        (banner) => TasteJoinScreen(topBanner: banner),
      ),
      route(
        TasteRoutes.deckSegment,
        TasteRoutes.deckName,
        (banner) => TasteDeckScreen(topBanner: banner),
      ),
      route(
        TasteRoutes.yoursSegment,
        TasteRoutes.yoursName,
        (banner) => YourTasteScreen(topBanner: banner),
      ),
      route(
        TasteRoutes.introductionSegment,
        TasteRoutes.introductionName,
        (banner) => IntroductionScreen(topBanner: banner),
      ),
      route(
        TasteRoutes.settingsSegment,
        TasteRoutes.settingsName,
        (banner) => TasteSettingsScreen(topBanner: banner),
        [
          route(
            TasteRoutes.profileSegment,
            TasteRoutes.profileName,
            (banner) => TasteProfileScreen(topBanner: banner),
          ),
        ],
      ),
    ],
  );
}
