import 'dart:async';

import 'package:flutter/services.dart';

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:material_ui/material_ui.dart';

import '../core/l10n/app_localizations.dart';
import '../core/ui/theme/app_theme.dart';
import '../core/ui/theme/look_controller.dart';
import '../core/ui/motion/relay_motion.dart';
import '../features/auth/application/session_controller.dart';
import '../features/auth/application/session_state.dart';
import '../features/chat/application/chat_providers.dart';
import '../features/chat/application/contact_action_controller.dart';
import '../features/chat/application/conversation_controller.dart';
import '../features/chat/application/saved_messages_providers.dart';
import '../features/taste/application/introduction_controller.dart';
import '../features/taste/application/taste_access_controller.dart';
import '../features/taste/application/taste_deck_controller.dart';
import '../services/engine/engine_service.dart';
import 'router/app_router.dart';
import 'together/reminder_alert_link.dart';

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
      // Before the pause: Android can end the app soon after it. The first sign
      // comes early enough for a save to start; the second one catches what the
      // keyboard still handed over (ADR-061).
      onInactive: _saveUnsentText,
      onHide: _saveUnsentText,
      onPause: () => ref.read(engineServiceProvider)?.pause(),
      onResume: _onResume,
    );
    // A session that opens in the foreground never leaves sync gated by a
    // pause the engine still holds (D1): the engine opens no socket while
    // paused (CE-047), and neither a login nor a restore resumes it. This also
    // covers an app reopened after Back, whose new engine service attaches to
    // the engine still paused, and an `onResume` that [_onResume] held back. A
    // running engine ignores `resume`. This observer stays the only lifecycle
    // caller (UIA-037).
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
    // Unsent text belongs to one account and is dropped at once when it ends or
    // changes. Watching the account from the chat would not do: a provider
    // nobody listens to is refreshed only when it is read again, so the text
    // would stay in memory after a sign-out. What an open chat has read ends
    // here too, so a mark of the old account can't start any more (ADR-032),
    // and so does the wait for a block it asked for (ADR-063) or for a change
    // in Memes (ADR-066).
    ref.listenManual<(String?, String?)>(
      sessionControllerProvider.select(
        (session) => (session.identity?.serverUrl, session.identity?.userId),
      ),
      (_, _) => ref
        ..invalidate(composerProvider)
        ..invalidate(contactActionProvider)
        ..invalidate(conversationControllerProvider)
        ..invalidate(savedMessagesReadProvider)
        ..invalidate(savedMessagesProvider)
        ..invalidate(savedMessageActionsProvider)
        ..invalidate(savedMessageLoaderProvider)
        ..invalidate(savedMessagesOnlineProvider)
        ..invalidate(tasteAccessProvider)
        ..invalidate(tasteDeckProvider)
        ..invalidate(introductionProvider),
    );
    ref.listenManual<void>(reminderAlertLinkProvider, (_, _) {});
    Future<void>.microtask(
      () => ref.read(sessionControllerProvider.notifier).restore(),
    );
  }

  void _saveUnsentText() => ref.read(openComposersProvider).saveNow();

  /// Resumes the engine, but not before the stored session has settled. A
  /// restore, or the retry a failed one offers, presents a single-use refresh
  /// token; an engine that kept its session over Back would spend one too when
  /// it resumes. The engine then presents its own token instead, but only for
  /// the same identity and while it still remembers spending the supplied one
  /// (ADR-017, CE-042). Even so, the session would rotate twice and sync before
  /// the app has settled it. The signed-in listener resumes instead, once the
  /// session is open.
  void _onResume() {
    final engine = ref.read(engineServiceProvider);
    switch (ref.read(sessionControllerProvider).status) {
      case SessionStatus.unknown || SessionStatus.restoreFailed:
        // Coming back still writes a rotation that storage refused (CE-042).
        unawaited(engine?.retryUnsavedCredentials());
      case SessionStatus.signedIn || SessionStatus.signedOut:
        engine?.resume();
    }
  }

  @override
  void dispose() {
    _lifecycleListener.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final router = ref.watch(appRouterProvider);
    final look = ref.watch(lookControllerProvider).look;
    return MaterialApp.router(
      onGenerateTitle: (context) => AppLocalizations.of(context).appTitle,
      localizationsDelegates: AppLocalizations.localizationsDelegates,
      supportedLocales: AppLocalizations.supportedLocales,
      theme: AppTheme.forLook(look),
      themeAnimationDuration: RelayMotion.of(context, RelayMotion.medium),
      builder: (context, child) => AnnotatedRegion<SystemUiOverlayStyle>(
        value: AppTheme.overlayFor(Theme.of(context).colorScheme),
        child: child!,
      ),
      routerConfig: router,
    );
  }
}
