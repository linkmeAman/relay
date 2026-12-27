import 'dart:async';

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';

import '../../core/l10n/app_localizations.dart';
import '../../core/ui/brand/relay_meme_icon.dart';
import '../../core/ui/components/relay_nav_bar.dart';
import '../../core/ui/tokens/relay_semantic_colors.dart';
import '../../features/auth/application/session_controller.dart';
import '../../features/chat/application/chat_providers.dart';
import '../../features/taste/application/taste_access_controller.dart';
import '../../features/taste/application/taste_deck_controller.dart';
import 'routes.dart';
import 'taste_routes.dart';

/// Three-place navigation shell when `RELAY_TASTE` is on (ADR-067): Chats,
/// Memes, You. Shows the bar on each place's root screen when the keyboard is
/// closed and hides it on deeper screens.
class TasteShell extends ConsumerStatefulWidget {
  const TasteShell({super.key, required this.shell, required this.path});

  final StatefulNavigationShell shell;
  final String path;

  @override
  ConsumerState<TasteShell> createState() => _TasteShellState();
}

class _TasteShellState extends ConsumerState<TasteShell> {
  GoRouter? _router;
  String? _routePath;
  late final AppLifecycleListener _lifecycle;

  @override
  void initState() {
    super.initState();
    _lifecycle = AppLifecycleListener(
      onResume: () {
        if (isTastePath(_routePath ?? widget.path)) _refreshTaste();
      },
    );
  }

  /// Asks what the person may do in Memes now. A page that opens for the first
  /// time asks by itself.
  void _refreshTaste() {
    if (ref.read(tasteAccessProvider.exists)) {
      unawaited(ref.read(tasteAccessProvider.notifier).refresh());
    }
  }

  void _choose(int index) {
    widget.shell.goBranch(
      index,
      initialLocation: index == widget.shell.currentIndex,
    );
    if (index == _tasteIndex) _refreshTaste();
  }

  static const int _tasteIndex = 1;

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    final router = GoRouter.of(context);
    if (_router != router) {
      _router?.routerDelegate.removeListener(_routeChanged);
      _router = router;
      _routePath = router
          .routerDelegate
          .currentConfiguration
          .lastOrNull
          ?.matchedLocation;
      router.routerDelegate.addListener(_routeChanged);
    }
  }

  void _routeChanged() {
    final path = _router
        ?.routerDelegate
        .currentConfiguration
        .lastOrNull
        ?.matchedLocation;
    if (path != _routePath) {
      setState(() => _routePath = path);
    }
  }

  @override
  void dispose() {
    _lifecycle.dispose();
    _router?.routerDelegate.removeListener(_routeChanged);
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final l10n = AppLocalizations.of(context);
    final colors = RelaySemanticColors.of(context);
    final identity = ref.watch(
      sessionControllerProvider.select((session) => session.identity),
    );
    final unreadChats = identity == null
        ? 0
        : ref.watch(
            conversationsProvider.select(
              (state) =>
                  state.value?.fold<int>(
                    0,
                    (sum, item) => sum + item.unreadCount,
                  ) ??
                  0,
            ),
          );
    // Opens the engine's Memes part with the app, not only with its screen, so
    // that answers which waited through a restart go out (ADR-065).
    if (identity != null) ref.listen(tasteUnsentProvider, (_, _) {});
    final path = _routePath ?? widget.path;
    final root =
        path == AppRoutes.chats ||
        path == AppRoutes.taste ||
        path == AppRoutes.you;
    return PopScope(
      canPop: !root || widget.shell.currentIndex == 0,
      onPopInvokedWithResult: (didPop, result) {
        if (!didPop && root && widget.shell.currentIndex != 0) {
          widget.shell.goBranch(0);
        }
      },
      child: Scaffold(
        body: widget.shell,
        extendBody: root,
        bottomNavigationBar:
            root && MediaQuery.viewInsetsOf(context).bottom == 0
            ? RelayNavBar(
                selectedIndex: widget.shell.currentIndex,
                onSelected: _choose,
                items: [
                  RelayNavItem(
                    area: colors.areaChats,
                    icon: const Icon(Icons.chat_bubble_outline_rounded),
                    selectedIcon: const Icon(Icons.chat_bubble_rounded),
                    label: l10n.navigationChats,
                    semantics: l10n.navigationTab(
                      l10n.navigationUnread(unreadChats),
                      1,
                      3,
                    ),
                    count: unreadChats,
                  ),
                  RelayNavItem(
                    area: colors.areaMemes,
                    icon: const RelayMemeIcon(),
                    selectedIcon: const RelayMemeIcon(filled: true),
                    label: l10n.tasteTitle,
                    semantics: l10n.navigationTab(l10n.tasteTitle, 2, 3),
                  ),
                  RelayNavItem(
                    area: colors.areaYou,
                    icon: const Icon(Icons.person_outline_rounded),
                    selectedIcon: const Icon(Icons.person_rounded),
                    label: l10n.youTitle,
                    semantics: l10n.navigationTab(l10n.youTitle, 3, 3),
                  ),
                ],
              )
            : null,
      ),
    );
  }
}
