import 'dart:async';

import 'package:flutter/foundation.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';

import '../../core/ui/navigation/push_once.dart';
import '../../features/campfire/application/campfire_share.dart';
import '../../features/auth/application/session_controller.dart';
import '../../features/auth/application/session_state.dart';
import '../../features/auth/presentation/widgets/server_chip.dart';
import '../../features/campfire/data/guest_campfire_repository.dart';
import '../../features/chat/application/chat_providers.dart';
import '../together/guest_progress_sheet.dart';
import '../../features/campfire/presentation/campfire_routes.dart';
import '../../features/campfire/presentation/screens/campfire_screen.dart';
import '../../features/campfire/presentation/widgets/campfire_share_sheet.dart';
import 'routes.dart';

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
        builder: (context, ref, _) => ref.watch(guestCampfireProvider) != null
            ? _GuestPlayPage(
                key: ValueKey(id),
                puzzleId: id,
                topBanner: topBanner(),
              )
            : CampfireScreen(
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

/// The puzzle page, for a guest or for an account.
class _GuestPlayPage extends ConsumerStatefulWidget {
  const _GuestPlayPage({
    super.key,
    required this.puzzleId,
    required this.topBanner,
  });

  final String puzzleId;
  final Widget topBanner;

  @override
  ConsumerState<_GuestPlayPage> createState() => _GuestPlayPageState();
}

class _GuestPlayPageState extends ConsumerState<_GuestPlayPage> {
  @override
  void initState() {
    super.initState();
    retryGuestProgress(ref);
  }

  /// Asks for a server first, as Welcome does: "Create account" on Sign in
  /// relies on it. A session to restore has its own.
  Future<void> _signIn({required bool restore}) async {
    if (!restore &&
        !await ensureServer(context, ref, releaseMode: kReleaseMode)) {
      return;
    }
    if (!mounted) return;
    await pushOnce(
      context,
      restore ? AppRoutes.restoreName : AppRoutes.signInName,
    );
  }

  @override
  Widget build(BuildContext context) {
    final (status, identity) = ref.watch(
      sessionControllerProvider.select((s) => (s.status, s.identity)),
    );
    final signedIn = status == SessionStatus.signedIn;
    final guest =
        status == SessionStatus.signedOut ||
        status == SessionStatus.restoreFailed;
    final restore = status == SessionStatus.restoreFailed;
    final progress = signedIn
        ? settledGuestProgress(ref.watch(guestProgressProvider))
        : null;
    final handle = signedIn ? ref.watch(myHandleProvider).value : null;
    // A link opens the puzzle with no page under it.
    final back = guest && !(ModalRoute.of(context)?.canPop ?? false)
        ? () => context.go(restore ? AppRoutes.restore : AppRoutes.welcome)
        : null;
    return PopScope(
      canPop: back == null,
      onPopInvokedWithResult: (didPop, _) {
        if (!didPop) back?.call();
      },
      child: CampfireScreen(
        puzzleId: widget.puzzleId,
        guest: guest,
        onSignIn: guest ? () => unawaited(_signIn(restore: restore)) : null,
        onGuestBack: back,
        onSaveGuest:
            identity != null &&
                handle != null &&
                progress != null &&
                progress.newForAccount
            ? () => showGuestProgressSheet(context, identity, handle, progress)
            : null,
        topBanner: guest ? null : widget.topBanner,
        onShare: guest || ref.watch(campfireChatPickerProvider) == null
            ? null
            : (puzzleId) => CampfireShareSheet.show(context, puzzleId),
      ),
    );
  }
}
