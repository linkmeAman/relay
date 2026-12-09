import 'package:flutter/foundation.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';

import '../../features/auth/application/session_controller.dart';
import '../../features/auth/application/session_state.dart';
import '../../features/auth/presentation/screens/check_email_screen.dart';
import '../../features/chat/presentation/screens/conversation_screen.dart';
import '../../features/chat/presentation/screens/new_chat_screen.dart';
import '../../features/auth/presentation/screens/forgot_password_screen.dart';
import '../../features/auth/presentation/screens/login_screen.dart';
import '../../features/auth/presentation/screens/register_screen.dart';
import '../../features/auth/presentation/screens/reset_password_screen.dart';
import '../../features/auth/presentation/screens/restore_screen.dart';
import '../../features/auth/presentation/screens/verify_email_screen.dart';
import '../navigation/home_shell.dart';
import 'routes.dart';

/// Screens a signed-in user may reach (everything else redirects to login).
const Set<String> _signedOutRoutes = {
  AppRoutes.login,
  AppRoutes.register,
  AppRoutes.checkEmail,
  AppRoutes.verifyEmail,
  AppRoutes.forgotPassword,
  AppRoutes.resetPassword,
};

/// The single go_router instance with the session redirect guard (UIA-030,
/// UIA-033).
final appRouterProvider = Provider<GoRouter>((ref) {
  final refresh = ValueNotifier<int>(0);
  ref.listen(sessionControllerProvider, (previous, next) {
    refresh.value += 1;
  });
  ref.onDispose(refresh.dispose);

  final router = GoRouter(
    initialLocation: AppRoutes.login,
    refreshListenable: refresh,
    redirect: (context, state) {
      final status = ref.read(sessionControllerProvider).status;
      final location = state.matchedLocation;
      final signedOutRoute = _signedOutRoutes.contains(location);
      if (status == SessionStatus.signedIn) {
        return (signedOutRoute || location == AppRoutes.restore)
            ? AppRoutes.home
            : null;
      }
      if (status == SessionStatus.restoreFailed) {
        return location == AppRoutes.restore ? null : AppRoutes.restore;
      }
      if (status == SessionStatus.unknown) {
        return null;
      }
      return signedOutRoute ? null : AppRoutes.login;
    },
    routes: [
      GoRoute(
        path: AppRoutes.login,
        name: AppRoutes.loginName,
        builder: (context, state) => const LoginScreen(),
      ),
      GoRoute(
        path: AppRoutes.register,
        name: AppRoutes.registerName,
        builder: (context, state) => const RegisterScreen(),
      ),
      GoRoute(
        path: AppRoutes.checkEmail,
        name: AppRoutes.checkEmailName,
        builder: (context, state) =>
            CheckEmailScreen(email: state.uri.queryParameters['email'] ?? ''),
      ),
      GoRoute(
        path: AppRoutes.verifyEmail,
        name: AppRoutes.verifyEmailName,
        builder: (context, state) => const VerifyEmailScreen(),
      ),
      GoRoute(
        path: AppRoutes.forgotPassword,
        name: AppRoutes.forgotPasswordName,
        builder: (context, state) => const ForgotPasswordScreen(),
      ),
      GoRoute(
        path: AppRoutes.resetPassword,
        name: AppRoutes.resetPasswordName,
        builder: (context, state) => const ResetPasswordScreen(),
      ),
      GoRoute(
        path: AppRoutes.restore,
        name: AppRoutes.restoreName,
        builder: (context, state) => const RestoreScreen(),
      ),
      GoRoute(
        path: AppRoutes.home,
        name: AppRoutes.homeName,
        routes: [
          GoRoute(
            path: AppRoutes.newChatLegacy,
            name: AppRoutes.newChatName,
            builder: (context, state) => const NewChatScreen(),
          ),
          GoRoute(
            path: AppRoutes.conversation,
            name: AppRoutes.conversationName,
            builder: (context, state) => ConversationScreen(
              conversationId: state.pathParameters['conversationId'] ?? '',
            ),
          ),
        ],
        builder: (context, state) => HomeShell(
          onSignOut: () =>
              ref.read(sessionControllerProvider.notifier).logout(),
        ),
      ),
    ],
  );
  ref.onDispose(router.dispose);
  return router;
});
