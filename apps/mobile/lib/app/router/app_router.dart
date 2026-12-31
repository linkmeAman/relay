import 'package:flutter/foundation.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';

import '../../core/ui/motion/relay_transitions.dart';
import '../../features/auth/application/session_controller.dart';
import '../../features/auth/application/session_state.dart';
import '../../features/auth/presentation/screens/forgot_password_screen.dart';
import '../../features/auth/presentation/screens/reset_password_screen.dart';
import '../../features/auth/presentation/screens/restore_screen.dart';
import '../../features/auth/presentation/screens/sign_in_screen.dart';
import '../../features/auth/presentation/screens/sign_up_screen.dart';
import '../../features/auth/presentation/screens/update_required_screen.dart';
import '../../features/auth/presentation/screens/verify_email_screen.dart';
import '../../features/auth/presentation/screens/welcome_screen.dart';
import '../../features/chat/application/chat_providers.dart';
import '../../features/chat/application/saved_messages_providers.dart';
import '../../features/chat/presentation/screens/blocked_people_screen.dart';
import '../../features/chat/presentation/screens/chat_info_screen.dart';
import '../../features/chat/presentation/screens/chats_screen.dart';
import '../../features/chat/presentation/screens/conversation_screen.dart';
import '../../features/chat/presentation/screens/new_chat_screen.dart';
import '../../features/chat/presentation/screens/report_sent_screen.dart';
import '../../features/chat/presentation/screens/saved_messages_screen.dart';
import '../../features/chat/presentation/widgets/credentials_unsaved_banner.dart';
import '../../features/devices/presentation/screens/devices_screen.dart';
import '../../features/profile/presentation/screens/you_screen.dart';
import '../../features/reminders/presentation/reminders_routes.dart';
import '../../features/reminders/presentation/screens/reminders_screen.dart';
import '../../features/settings/presentation/screens/licenses_screen.dart';
import '../../features/settings/presentation/screens/look_screen.dart';
import '../../features/settings/presentation/screens/settings_screen.dart';
import '../../features/settings/presentation/screens/delete_account_screen.dart';
import '../screens/boot_screen.dart';
import '../taste_switch.dart';
import '../update_required_provider.dart';
import 'campfire_route.dart';
import 'page_stack_observer.dart';
import 'routes.dart';
import 'taste_routes.dart';
import 'taste_shell.dart';

/// Screens only a signed-out user may see (`design/12` §2).
const Set<String> _signedOutPaths = {
  AppRoutes.welcome,
  AppRoutes.signUp,
  AppRoutes.signIn,
  AppRoutes.verifyEmail,
  AppRoutes.forgotPassword,
  AppRoutes.resetPassword,
};

/// The query parameters each signed-out route reads; every other parameter
/// is dropped (`design/12` §3, `design/13` §5).
const Map<String, Set<String>> _signedOutParams = {
  AppRoutes.verifyEmail: {AppRoutes.emailParam},
  AppRoutes.resetPassword: {AppRoutes.emailParam},
  AppRoutes.signIn: {AppRoutes.handleParam, AppRoutes.verifiedParam},
};

/// Exact signed-in routes other than the paths of one chat.
const Set<String> _signedInExactPaths = {
  AppRoutes.chats,
  AppRoutes.newChat,
  AppRoutes.you,
  AppRoutes.devices,
  AppRoutes.settings,
  AppRoutes.blockedPeople,
  AppRoutes.deleteAccount,
  AppRoutes.licenses,
  AppRoutes.look,
  AppRoutes.reminders,
  AppRoutes.savedMessages,
};

/// A chat, one conversation-ID segment, its info page or the page after a
/// report. Nothing else may follow the ID.
bool _isChatPath(String path) {
  const prefix = '/conversations/';
  if (!path.startsWith(prefix)) return false;
  return switch (path.substring(prefix.length).split('/')) {
    [final id] ||
    [
      final id,
      AppRoutes.chatInfoSegment || AppRoutes.reportSentSegment,
    ] => id.isNotEmpty,
    _ => false,
  };
}

/// Screens only a signed-in user may see: declared signed-in routes, a chat
/// and the pages over it, and a puzzle.
bool _isSignedInPath(String path) =>
    _signedInExactPaths.contains(path) ||
    _isChatPath(path) ||
    isCampfirePath(path);

/// The redirect guard (UIA-033, `design/12` §3) as a pure function of the
/// session [status], the app-wide [updateRequired] flag and the requested
/// [uri]: the location to go to instead, or null to stay.
@visibleForTesting
String? appRedirect({
  required SessionStatus status,
  required bool updateRequired,
  required Uri uri,
  bool taste = false,
}) {
  final path = uri.path;
  if (updateRequired) {
    return path == AppRoutes.updateRequired ? null : AppRoutes.updateRequired;
  }
  switch (status) {
    case SessionStatus.unknown:
      return path == AppRoutes.boot ? null : AppRoutes.boot;
    case SessionStatus.restoreFailed:
      return path == AppRoutes.restore ? null : AppRoutes.restore;
    case SessionStatus.signedIn:
      if (taste && isTastePath(path)) {
        return tastePaths.contains(path) ? null : AppRoutes.taste;
      }
      return _isSignedInPath(path) ? null : AppRoutes.chats;
    case SessionStatus.signedOut:
      if (!_signedOutPaths.contains(path)) return AppRoutes.welcome;
      // Each route keeps only the parameters it reads.
      final allowed = _signedOutParams[path] ?? const <String>{};
      final keep = {
        for (final entry in uri.queryParameters.entries)
          if (allowed.contains(entry.key)) entry.key: entry.value,
      };
      if (mapEquals(uri.queryParameters, keep)) return null;
      return Uri(
        path: path,
        queryParameters: keep.isEmpty ? null : keep,
      ).toString();
  }
}

Page<void> _fadeThrough(GoRouterState state, Widget child) =>
    RelayFadeThroughPage<void>(key: state.pageKey, child: child);

Page<void> _sharedAxis(GoRouterState state, Widget child) =>
    RelaySharedAxisPage<void>(key: state.pageKey, child: child);

/// Drill-downs use the platform transition from the theme: predictive back
/// on Android and the Cupertino edge swipe on iOS (`design/10` §9).
Page<void> _drillDown(GoRouterState state, Widget child) =>
    MaterialPage<void>(key: state.pageKey, child: child);

String? _email(GoRouterState state) =>
    state.uri.queryParameters[AppRoutes.emailParam];

/// The single go_router instance with the session redirect guard (UIA-030,
/// UIA-033). Sign-out and the server URL cross feature lines, so the router
/// injects them into You and Settings (`design/12` §6, UIA-010).
final appRouterProvider = Provider<GoRouter>((ref) {
  final taste = ref.watch(tasteSwitchProvider);
  final savedMessagesAvailable = ref.watch(savedMessagesAvailableProvider);
  final refresh = ValueNotifier<int>(0);
  final credentialsUnsaved = ValueNotifier<bool>(
    ref.read(sessionControllerProvider).credentialsUnsaved,
  );
  ref.listen(sessionControllerProvider, (previous, next) {
    if (taste &&
        (previous?.identity?.userId != next.identity?.userId ||
            previous?.identity?.serverUrl != next.identity?.serverUrl)) {
      ref.invalidate(conversationsProvider);
    }
    refresh.value += 1;
    if (credentialsUnsaved.value != next.credentialsUnsaved) {
      credentialsUnsaved.value = next.credentialsUnsaved;
    }
  });
  ref.listen(updateRequiredProvider, (previous, next) {
    refresh.value += 1;
  });
  ref.onDispose(refresh.dispose);
  ref.onDispose(credentialsUnsaved.dispose);
  final pages = PageStackObserver();

  GoRoute chatsRoute() => GoRoute(
    path: AppRoutes.chats,
    name: AppRoutes.chatsName,
    pageBuilder: (context, state) => _fadeThrough(
      state,
      ChatsScreen(
        onSignOut: () => ref.read(sessionControllerProvider.notifier).logout(),
        credentialsUnsaved: credentialsUnsaved,
        showYou: !taste,
      ),
    ),
    routes: [
      GoRoute(
        path: AppRoutes.newChatSegment,
        name: AppRoutes.newChatName,
        pageBuilder: (context, state) => _drillDown(
          state,
          NewChatScreen(
            topBanner: CredentialsUnsavedBanner(unsaved: credentialsUnsaved),
          ),
        ),
      ),
    ],
  );

  GoRoute youRoute() => GoRoute(
    path: AppRoutes.you,
    name: AppRoutes.youName,
    pageBuilder: (context, state) => _drillDown(
      state,
      YouScreen(
        tasteEnabled: taste,
        savedMessagesAvailable: savedMessagesAvailable,
        onSignOut: () => ref.read(sessionControllerProvider.notifier).logout(),
        topBanner: CredentialsUnsavedBanner(unsaved: credentialsUnsaved),
      ),
    ),
    routes: [
      GoRoute(
        path: AppRoutes.devicesSegment,
        name: AppRoutes.devicesName,
        pageBuilder: (context, state) => _drillDown(
          state,
          DevicesScreen(
            topBanner: CredentialsUnsavedBanner(unsaved: credentialsUnsaved),
          ),
        ),
      ),
      GoRoute(
        path: AppRoutes.settingsSegment,
        name: AppRoutes.settingsName,
        pageBuilder: (context, state) => _drillDown(
          state,
          SettingsScreen(
            serverUrl: ref.read(sessionControllerProvider).identity?.serverUrl,
            topBanner: CredentialsUnsavedBanner(unsaved: credentialsUnsaved),
          ),
        ),
        routes: [
          GoRoute(
            path: AppRoutes.lookSegment,
            name: AppRoutes.lookName,
            pageBuilder: (context, state) =>
                _drillDown(state, const LookScreen()),
          ),
          GoRoute(
            path: AppRoutes.deleteAccountSegment,
            name: AppRoutes.deleteAccountName,
            pageBuilder: (context, state) => _drillDown(
              state,
              DeleteAccountScreen(
                onDelete: ref
                    .read(sessionControllerProvider.notifier)
                    .deleteAccount,
                topBanner: CredentialsUnsavedBanner(
                  unsaved: credentialsUnsaved,
                ),
              ),
            ),
          ),
          GoRoute(
            path: AppRoutes.blockedPeopleSegment,
            name: AppRoutes.blockedPeopleName,
            pageBuilder: (context, state) => _drillDown(
              state,
              BlockedPeopleScreen(
                topBanner: CredentialsUnsavedBanner(
                  unsaved: credentialsUnsaved,
                ),
              ),
            ),
          ),
          GoRoute(
            path: AppRoutes.licensesSegment,
            name: AppRoutes.licensesName,
            pageBuilder: (context, state) => _drillDown(
              state,
              LicensesScreen(
                topBanner: CredentialsUnsavedBanner(
                  unsaved: credentialsUnsaved,
                ),
                showTopBanner: credentialsUnsaved,
              ),
            ),
          ),
        ],
      ),
    ],
  );

  Uri? pendingTasteLink;
  final router = GoRouter(
    initialLocation: AppRoutes.boot,
    observers: [pages],
    refreshListenable: refresh,
    redirect: (context, state) {
      final status = ref.read(sessionControllerProvider).status;
      final updateRequired = ref.read(updateRequiredProvider);
      if (taste &&
          status == SessionStatus.unknown &&
          isTastePath(state.uri.path)) {
        pendingTasteLink = state.uri;
      }
      if (status == SessionStatus.signedOut || updateRequired) {
        pendingTasteLink = null;
      }
      if (status == SessionStatus.signedIn &&
          !updateRequired &&
          pendingTasteLink != null) {
        final link = pendingTasteLink;
        pendingTasteLink = null;
        if (link != null) {
          return appRedirect(
                status: status,
                updateRequired: updateRequired,
                uri: link,
                taste: taste,
              ) ??
              link.toString();
        }
      }
      return appRedirect(
        status: status,
        updateRequired: updateRequired,
        uri: state.uri,
        taste: taste,
      );
    },
    routes: [
      GoRoute(
        path: AppRoutes.boot,
        name: AppRoutes.bootName,
        pageBuilder: (context, state) =>
            _fadeThrough(state, const BootScreen()),
      ),
      GoRoute(
        path: AppRoutes.welcome,
        name: AppRoutes.welcomeName,
        pageBuilder: (context, state) =>
            _fadeThrough(state, const WelcomeScreen()),
      ),
      GoRoute(
        path: AppRoutes.signUp,
        name: AppRoutes.signUpName,
        pageBuilder: (context, state) =>
            _sharedAxis(state, const SignUpScreen()),
      ),
      GoRoute(
        path: AppRoutes.signIn,
        name: AppRoutes.signInName,
        pageBuilder: (context, state) => _sharedAxis(
          state,
          SignInScreen(
            handle: state.uri.queryParameters[AppRoutes.handleParam],
            verified: state.uri.queryParameters[AppRoutes.verifiedParam] == '1',
          ),
        ),
      ),
      GoRoute(
        path: AppRoutes.verifyEmail,
        name: AppRoutes.verifyEmailName,
        pageBuilder: (context, state) =>
            _sharedAxis(state, VerifyEmailScreen(email: _email(state))),
      ),
      GoRoute(
        path: AppRoutes.forgotPassword,
        name: AppRoutes.forgotPasswordName,
        pageBuilder: (context, state) =>
            _sharedAxis(state, const ForgotPasswordScreen()),
      ),
      GoRoute(
        path: AppRoutes.resetPassword,
        name: AppRoutes.resetPasswordName,
        pageBuilder: (context, state) =>
            _sharedAxis(state, ResetPasswordScreen(email: _email(state))),
      ),
      GoRoute(
        path: AppRoutes.restore,
        name: AppRoutes.restoreName,
        pageBuilder: (context, state) =>
            _fadeThrough(state, const RestoreScreen()),
      ),
      GoRoute(
        path: AppRoutes.updateRequired,
        name: AppRoutes.updateRequiredName,
        pageBuilder: (context, state) =>
            _fadeThrough(state, const UpdateRequiredScreen()),
      ),
      if (taste)
        StatefulShellRoute.indexedStack(
          // The pages inside the places lie under a chat, never over it.
          notifyRootObserver: false,
          builder: (context, state, shell) =>
              TasteShell(shell: shell, path: state.uri.path),
          branches: [
            StatefulShellBranch(routes: [chatsRoute()]),
            StatefulShellBranch(
              routes: [
                tasteRoute(
                  page: _drillDown,
                  topBanner: () =>
                      CredentialsUnsavedBanner(unsaved: credentialsUnsaved),
                ),
              ],
            ),
            StatefulShellBranch(routes: [youRoute()]),
          ],
        )
      else ...[
        chatsRoute(),
        youRoute(),
      ],
      campfireRoute(
        page: _drillDown,
        topBanner: () => CredentialsUnsavedBanner(unsaved: credentialsUnsaved),
      ),
      GoRoute(
        path: AppRoutes.savedMessages,
        name: AppRoutes.savedMessagesName,
        pageBuilder: (context, state) => _drillDown(
          state,
          SavedMessagesScreen(
            conversationId:
                state.uri.queryParameters[AppRoutes.conversationIdParam],
            topBanner: CredentialsUnsavedBanner(unsaved: credentialsUnsaved),
          ),
        ),
      ),
      GoRoute(
        path: AppRoutes.reminders,
        name: AppRoutes.remindersName,
        pageBuilder: (context, state) => _drillDown(
          state,
          RemindersScreen(
            openId: state.uri.queryParameters[RemindersRoutes.openParam],
            topBanner: CredentialsUnsavedBanner(unsaved: credentialsUnsaved),
          ),
        ),
      ),
      GoRoute(
        path: AppRoutes.conversation,
        name: AppRoutes.conversationName,
        pageBuilder: (context, state) {
          final id = state.pathParameters[AppRoutes.conversationIdParam] ?? '';
          return _drillDown(
            state,
            ConversationScreen(
              // Going from one chat to another keeps the page; the key keeps
              // the state of the two apart.
              key: ValueKey(id),
              conversationId: id,
              messageId: state.uri.queryParameters[AppRoutes.messageIdParam],
              credentialsUnsaved: credentialsUnsaved,
              pages: pages,
            ),
          );
        },
        routes: [
          GoRoute(
            path: AppRoutes.chatInfoSegment,
            name: AppRoutes.chatInfoName,
            pageBuilder: (context, state) => _drillDown(
              state,
              ChatInfoScreen(
                conversationId:
                    state.pathParameters[AppRoutes.conversationIdParam] ?? '',
                topBanner: CredentialsUnsavedBanner(
                  unsaved: credentialsUnsaved,
                ),
              ),
            ),
          ),
          GoRoute(
            path: AppRoutes.reportSentSegment,
            name: AppRoutes.reportSentName,
            // Only the answer of the server leads here (ADR-072). A link holds
            // none, so it gives the chat.
            redirect: (context, state) => state.extra is bool
                ? null
                : state.namedLocation(
                    AppRoutes.conversationName,
                    pathParameters: state.pathParameters,
                  ),
            pageBuilder: (context, state) => _drillDown(
              state,
              ReportSentScreen(
                blocked: state.extra == true,
                topBanner: CredentialsUnsavedBanner(
                  unsaved: credentialsUnsaved,
                ),
              ),
            ),
          ),
        ],
      ),
    ],
  );
  ref.onDispose(router.dispose);
  return router;
});
