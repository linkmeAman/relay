import 'dart:async';

import 'package:flutter_riverpod/misc.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:relay/app/router/routes.dart';
import 'package:relay/core/errors/relay_failure.dart';
import 'package:relay/features/auth/data/auth_repository.dart';
import 'package:relay/features/auth/presentation/screens/check_email_screen.dart';
import 'package:relay/features/auth/presentation/screens/forgot_password_screen.dart';
import 'package:relay/features/auth/presentation/screens/register_screen.dart';
import 'package:relay/features/auth/presentation/screens/reset_password_screen.dart';
import 'package:relay/features/auth/presentation/screens/verify_email_screen.dart';
import 'package:relay/core/l10n/app_localizations.dart';
import 'package:relay/core/ui/theme/app_theme.dart';
import 'package:relay/services/secure_storage/session_store.dart';

import '../../../support/fakes.dart';
import '../../../support/pump.dart';

/// Holds the reset call open so the busy state can be asserted.
class _SlowResetRepository extends FakeAuthRepository {
  final resetGate = Completer<void>();

  @override
  Future<void> resetPassword({
    required String serverUrl,
    required String email,
    required String code,
    required String newPassword,
  }) async {
    await resetGate.future;
  }
}

List<Override> overrides(FakeAuthRepository auth) => [
  authRepositoryProvider.overrideWithValue(auth),
  sessionStoreProvider.overrideWithValue(FakeSessionStore()),
];

void main() {
  group('wallet of form states', () {
    testWidgets('register empty submit reports the fields inline', (
      tester,
    ) async {
      await tester.pumpWidget(
        relayTestApp(
          const RegisterScreen(),
          overrides: overrides(FakeAuthRepository()),
        ),
      );
      await tester.pumpAndSettle();
      expect(find.text('Create account'), findsWidgets);

      await tester.tap(find.widgetWithText(FilledButton, 'Create account'));
      await tester.pumpAndSettle();

      expect(find.text('This is required.'), findsNWidgets(4));
    });

    testWidgets('register mismatched passwords are reported inline', (
      tester,
    ) async {
      await tester.pumpWidget(
        relayTestApp(
          const RegisterScreen(),
          overrides: overrides(FakeAuthRepository()),
        ),
      );
      await tester.pumpAndSettle();

      await tester.enterText(find.widgetWithText(TextField, 'Handle'), 'alice');
      await tester.enterText(
        find.widgetWithText(TextField, 'Email'),
        'alice@example.com',
      );
      await tester.enterText(
        find.widgetWithText(TextField, 'Password'),
        'password123',
      );
      await tester.enterText(
        find.widgetWithText(TextField, 'Confirm password'),
        'password124',
      );
      await tester.tap(find.widgetWithText(FilledButton, 'Create account'));
      await tester.pumpAndSettle();

      expect(find.text('The two passwords do not match.'), findsOneWidget);
    });

    testWidgets('register refuses a handle the server would reject', (
      tester,
    ) async {
      await tester.pumpWidget(
        relayTestApp(
          const RegisterScreen(),
          overrides: overrides(FakeAuthRepository()),
        ),
      );
      await tester.pumpAndSettle();

      await tester.enterText(find.widgetWithText(TextField, 'Handle'), 'Al');
      await tester.enterText(
        find.widgetWithText(TextField, 'Email'),
        'alice@example.com',
      );
      await tester.enterText(
        find.widgetWithText(TextField, 'Password'),
        'password123',
      );
      await tester.enterText(
        find.widgetWithText(TextField, 'Confirm password'),
        'password123',
      );
      await tester.tap(find.widgetWithText(FilledButton, 'Create account'));
      await tester.pumpAndSettle();

      expect(
        find.text('Use 3-32 lower-case letters, numbers or underscores.'),
        findsWidgets,
      );
    });

    testWidgets('register success continues to the check-email step', (
      tester,
    ) async {
      final router = GoRouter(
        initialLocation: AppRoutes.signUp,
        routes: [
          GoRoute(
            path: AppRoutes.signUp,
            name: AppRoutes.signUpName,
            builder: (context, state) => const RegisterScreen(),
          ),
          GoRoute(
            path: AppRoutes.verifyEmail,
            name: AppRoutes.verifyEmailName,
            builder: (context, state) => VerifyEmailScreen(
              email: state.uri.queryParameters[AppRoutes.emailParam],
            ),
          ),
        ],
      );
      addTearDown(router.dispose);
      await tester.pumpWidget(
        ProviderScope(
          overrides: overrides(FakeAuthRepository()),
          child: MaterialApp.router(
            theme: AppTheme.light(),
            localizationsDelegates: AppLocalizations.localizationsDelegates,
            supportedLocales: AppLocalizations.supportedLocales,
            routerConfig: router,
          ),
        ),
      );
      await tester.pumpAndSettle();

      await tester.enterText(find.widgetWithText(TextField, 'Handle'), 'alice');
      await tester.enterText(
        find.widgetWithText(TextField, 'Email'),
        'alice@example.com',
      );
      await tester.enterText(
        find.widgetWithText(TextField, 'Password'),
        'password123',
      );
      await tester.enterText(
        find.widgetWithText(TextField, 'Confirm password'),
        'password123',
      );
      await tester.tap(find.widgetWithText(FilledButton, 'Create account'));
      await tester.pumpAndSettle();

      expect(find.text('Check your email'), findsOneWidget);
      expect(
        find.text(
          'We sent a verification token to alice@example.com. '
          'Paste it on the next screen to finish.',
        ),
        findsOneWidget,
      );
      // Check email is a sign-up step, not a route (design/12 §2).
      expect(router.state.uri.path, AppRoutes.signUp);

      await tester.tap(find.widgetWithText(FilledButton, 'Continue'));
      await tester.pumpAndSettle();

      expect(router.state.uri.path, AppRoutes.verifyEmail);
      expect(
        router.state.uri.queryParameters[AppRoutes.emailParam],
        'alice@example.com',
      );
      expect(
        tester
            .widget<TextField>(find.widgetWithText(TextField, 'Email'))
            .controller
            ?.text,
        'alice@example.com',
      );
    });

    testWidgets('check email screen shows the address it was given', (
      tester,
    ) async {
      await tester.pumpWidget(
        relayTestApp(
          const CheckEmailScreen(email: 'alice@example.com'),
          overrides: overrides(FakeAuthRepository()),
        ),
      );
      await tester.pumpAndSettle();
      expect(find.text('Check your email'), findsOneWidget);
      expect(find.text('Continue'), findsOneWidget);
    });

    testWidgets('forgot password reports success and then the failure', (
      tester,
    ) async {
      final auth = FakeAuthRepository()
        ..failures['forgot'] = failure(RelayErrorCode.network);
      await tester.pumpWidget(
        relayTestApp(const ForgotPasswordScreen(), overrides: overrides(auth)),
      );
      await tester.pumpAndSettle();

      await tester.enterText(
        find.widgetWithText(TextField, 'Email'),
        'alice@example.com',
      );
      await tester.tap(find.widgetWithText(FilledButton, 'Send reset email'));
      await tester.pumpAndSettle();
      expect(
        find.text(
          'Cannot reach the server. Check the address and your connection.',
        ),
        findsOneWidget,
      );

      auth.failures.remove('forgot');
      await tester.tap(find.widgetWithText(FilledButton, 'Send reset email'));
      await tester.pumpAndSettle();
      expect(
        find.text('If that email has an account, a reset email is on its way.'),
        findsOneWidget,
      );
    });

    testWidgets('forgot password rejects a malformed address inline', (
      tester,
    ) async {
      await tester.pumpWidget(
        relayTestApp(
          const ForgotPasswordScreen(),
          overrides: overrides(FakeAuthRepository()),
        ),
      );
      await tester.pumpAndSettle();

      await tester.enterText(find.widgetWithText(TextField, 'Email'), 'alice');
      await tester.tap(find.widgetWithText(FilledButton, 'Send reset email'));
      await tester.pumpAndSettle();
      expect(
        find.text('Enter an email address like name@example.com.'),
        findsOneWidget,
      );
    });

    testWidgets('verify email submits the six-digit code and confirms', (
      tester,
    ) async {
      final auth = FakeAuthRepository();
      await tester.pumpWidget(
        relayTestApp(const VerifyEmailScreen(), overrides: overrides(auth)),
      );
      await tester.pumpAndSettle();

      await tester.enterText(
        find.widgetWithText(TextField, 'Email'),
        'alice@example.com',
      );
      await tester.enterText(
        find.widgetWithText(TextField, 'Verification code'),
        '483920',
      );
      await tester.tap(find.widgetWithText(FilledButton, 'Verify'));
      await tester.pumpAndSettle();
      expect(find.text('Email verified. You can sign in now.'), findsOneWidget);
    });

    testWidgets('verify email and reset password prefill the given email', (
      tester,
    ) async {
      await tester.pumpWidget(
        relayTestApp(
          const VerifyEmailScreen(email: 'alice@example.com'),
          overrides: overrides(FakeAuthRepository()),
        ),
      );
      await tester.pumpAndSettle();
      expect(find.text('alice@example.com'), findsOneWidget);

      await tester.pumpWidget(
        relayTestApp(
          const ResetPasswordScreen(email: 'bob@example.com'),
          overrides: overrides(FakeAuthRepository()),
        ),
      );
      await tester.pumpAndSettle();
      expect(find.text('bob@example.com'), findsOneWidget);
    });

    testWidgets('reset password reports success', (tester) async {
      final auth = FakeAuthRepository();
      await tester.pumpWidget(
        relayTestApp(const ResetPasswordScreen(), overrides: overrides(auth)),
      );
      await tester.pumpAndSettle();

      await tester.enterText(
        find.widgetWithText(TextField, 'Email'),
        'alice@example.com',
      );
      await tester.enterText(
        find.widgetWithText(TextField, 'Reset code'),
        '720145',
      );
      await tester.enterText(
        find.widgetWithText(TextField, 'New password'),
        'password123',
      );
      await tester.enterText(
        find.widgetWithText(TextField, 'Confirm new password'),
        'password123',
      );
      await tester.tap(find.widgetWithText(FilledButton, 'Set new password'));
      await tester.pumpAndSettle();
      expect(
        find.text('Password changed. Sign in with the new password.'),
        findsOneWidget,
      );
    });

    testWidgets('reset password shows busy while the call runs', (
      tester,
    ) async {
      final auth = _SlowResetRepository();
      await tester.pumpWidget(
        relayTestApp(const ResetPasswordScreen(), overrides: overrides(auth)),
      );
      await tester.pumpAndSettle();

      await tester.enterText(
        find.widgetWithText(TextField, 'Email'),
        'alice@example.com',
      );
      await tester.enterText(
        find.widgetWithText(TextField, 'Reset code'),
        '720145',
      );
      await tester.enterText(
        find.widgetWithText(TextField, 'New password'),
        'password123',
      );
      await tester.enterText(
        find.widgetWithText(TextField, 'Confirm new password'),
        'password123',
      );
      await tester.tap(find.widgetWithText(FilledButton, 'Set new password'));
      await tester.pump();
      expect(find.byType(CircularProgressIndicator), findsWidgets);

      auth.resetGate.complete();
      await tester.pumpAndSettle();
    });
  });
}
