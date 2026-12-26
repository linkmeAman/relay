import 'package:flutter/widgets.dart';
import 'package:go_router/go_router.dart';

import '../memes_not_available_screen.dart';
import 'routes.dart';

/// Whether [path] belongs to the Memes area (`/memes` or `/memes/...`).
bool isTastePath(String path) =>
    path == AppRoutes.taste || path.startsWith('${AppRoutes.taste}/');

/// The `/memes` branch of the router when `RELAY_TASTE` is on. Real Memes
/// screens from Part A2 replace [MemesNotAvailableScreen] here.
GoRoute tasteRoute({
  required Page<void> Function(GoRouterState state, Widget child) page,
  required Widget Function() topBanner,
}) {
  return GoRoute(
    path: AppRoutes.taste,
    name: AppRoutes.tasteName,
    pageBuilder: (context, state) =>
        page(state, MemesNotAvailableScreen(topBanner: topBanner())),
  );
}
