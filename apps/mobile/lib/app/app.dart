import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:material_ui/material_ui.dart';

import '../core/l10n/app_localizations.dart';
import '../core/ui/theme/app_theme.dart';
import '../features/auth/application/session_controller.dart';
import '../features/auth/application/session_state.dart';
import '../services/engine/engine_service.dart';
import 'router/app_router.dart';

/// App composition (UIA-001, UIA-037): theme, router, lifecycle observer, and
/// the one-time session restore.
class RelayApp extends ConsumerStatefulWidget {
  const RelayApp({super.key});

  @override
  ConsumerState<RelayApp> createState() => _RelayAppState();
}

class _RelayAppState extends ConsumerState<RelayApp> {
  late final AppLifecycleListener _lifecycleListener;

  @override
  void initState() {
    super.initState();
    _lifecycleListener = AppLifecycleListener(
      onPause: () => ref.read(engineServiceProvider)?.pause(),
      onResume: () => ref.read(engineServiceProvider)?.resume(),
    );
    // A sign-in in the foreground never leaves sync gated by a pause the
    // engine still holds (D1): the engine opens no socket while paused
    // (CE-047), and a login alone does not resume it. `resume` is a no-op
    // unless a pause is held. This observer stays the only lifecycle caller
    // (UIA-037).
    ref.listenManual<SessionStatus>(
      sessionControllerProvider.select((session) => session.status),
      (previous, next) {
        if (next != SessionStatus.signedIn || previous == next) return;
        if (WidgetsBinding.instance.lifecycleState !=
            AppLifecycleState.resumed) {
          return;
        }
        ref.read(engineServiceProvider)?.resume();
      },
    );
    Future<void>.microtask(
      () => ref.read(sessionControllerProvider.notifier).restore(),
    );
  }

  @override
  void dispose() {
    _lifecycleListener.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final router = ref.watch(appRouterProvider);
    return MaterialApp.router(
      onGenerateTitle: (context) => AppLocalizations.of(context).appTitle,
      localizationsDelegates: AppLocalizations.localizationsDelegates,
      supportedLocales: AppLocalizations.supportedLocales,
      theme: AppTheme.light(),
      darkTheme: AppTheme.dark(),
      themeMode: ThemeMode.system,
      routerConfig: router,
    );
  }
}
