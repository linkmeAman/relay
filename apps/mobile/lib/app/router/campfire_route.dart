import 'package:flutter/widgets.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';

import '../../features/campfire/application/campfire_share.dart';
import '../../features/campfire/presentation/campfire_routes.dart';
import '../../features/campfire/presentation/screens/campfire_screen.dart';
import '../../features/campfire/presentation/widgets/campfire_share_sheet.dart';

/// Whether [path] is a puzzle: one segment after `/campfire`, and nothing else.
bool isCampfirePath(String path) => switch (path.split('/')) {
  ['', CampfireRoutes.name, final id] => id.isNotEmpty,
  _ => false,
};

/// The Campfire page, on the navigator of the app and so above the bottom bar
/// of the Memes build.
GoRoute campfireRoute({
  required Page<void> Function(GoRouterState state, Widget child) page,
  required Widget Function() topBanner,
}) => GoRoute(
  path: CampfireRoutes.path,
  name: CampfireRoutes.name,
  pageBuilder: (context, state) {
    final id = state.pathParameters[CampfireRoutes.puzzleParam] ?? '';
    return page(
      state,
      Consumer(
        builder: (context, ref, _) => CampfireScreen(
          key: ValueKey(id),
          puzzleId: id,
          topBanner: topBanner(),
          onShare: ref.watch(campfireChatPickerProvider) == null
              ? null
              : (puzzleId) => CampfireShareSheet.show(context, puzzleId),
        ),
      ),
    );
  },
);
