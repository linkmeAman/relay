import 'dart:async';

import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:relay/app/router/routes.dart';
import 'package:relay/core/errors/relay_failure.dart';
import 'package:relay/features/auth/presentation/screens/reset_password_screen.dart';

import '../../../support/fakes.dart';
import '../../../support/one_page.dart';
import '../../../support/pump.dart';
import 'auth_test_app.dart';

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
    return super.resetPassword(
      serverUrl: serverUrl,
      email: email,
      code: code,
      newPassword: newPassword,
    );
  }
}

/// Holds the forgot (resend) call open so the resending state can be
/// asserted (cubic P2, reset_password_screen.dart:248).
class _SlowForgotRepository extends FakeAuthRepository {
  final forgotGate = Completer<void>();
  int forgotCalls = 0;

  @override
  Future<void> forgotPassword({
    required String serverUrl,
    required String email,
  }) async {
    forgotCalls += 1;
    await forgotGate.future;
    return super.forgotPassword(serverUrl: serverUrl, email: email);
  }
}

Future<AuthTestApp> _pump(
  WidgetTester tester, {
  FakeAuthRepository? auth,
  String location = '/reset-password?email=alice@example.com',
  TextScaler textScaler = TextScaler.noScaling,
  ThemeMode themeMode = ThemeMode.light,
}) async {
  final app = AuthTestApp(auth: auth);
  await app.pump(
    tester,
    location: location,
    textScaler: textScaler,
    themeMode: themeMode,
    screens: {
      AppRoutes.resetPassword: (state) => ResetPasswordScreen(
        email: state.uri.queryParameters[AppRoutes.emailParam],
      ),
    },
  );
  return app;
}

Future<void> _fill(WidgetTester tester, {String code = '720145'}) async {
  await tester.enterText(authCodeInput, code);
  await tester.pumpAndSettle();
  await tester.enterText(authField('New password'), 'password123');
  await tester.pumpAndSettle();
}

void main() {
  // Ported from screens_test "verify email and reset password prefill the
  // given email": the address shows masked and is the one submitted.
  testWidgets('shows the masked email from the route', (tester) async {
    await _pump(tester, location: '/reset-password?email=bob@example.com');

    expect(find.text('Enter your code'), findsOneWidget);
    expect(
      find.text(
        "If an account uses b•••@example.com, we've sent it a "
        '6-digit code. $authCodeHelp',
      ),
      findsOneWidget,
    );
    expect(authField('Email'), findsNothing);
    expect(find.bySemanticsLabel('Step 2 of 2'), findsOneWidget);
  });

  testWidgets('without an email it says to enter it and the code', (
    tester,
  ) async {
    await _pump(tester, location: AppRoutes.resetPassword);

    expect(
      find.text(
        "Enter your account's email and the 6-digit code. $authCodeHelp",
      ),
      findsOneWidget,
    );
    expect(authField('Email'), findsOneWidget);
  });

  testWidgets('the keyboard does not correct the email when asked', (
    tester,
  ) async {
    await _pump(tester, location: AppRoutes.resetPassword);

    expect(authField('Email'), findsOneWidget);
    final editable = tester.widget<EditableText>(
      find.descendant(
        of: authField('Email'),
        matching: find.byType(EditableText),
      ),
    );
    expect(editable.autocorrect, isFalse);
  });

  testWidgets('the sixth digit moves to the password without submitting', (
    tester,
  ) async {
    final app = await _pump(tester);

    await tester.enterText(authCodeInput, '720145');
    await tester.pumpAndSettle();

    expect(app.auth.lastResetCode, isNull);
    final password = tester.widget<TextField>(authField('New password'));
    expect(password.focusNode?.hasFocus, isTrue);
    expect(
      tester.widget<FilledButton>(authCta('Set new password')).onPressed,
      isNull,
    );
  });

  // Ported from email_code_test "reset password submits the typed email and
  // code" and screens_test "reset password reports success".
  testWidgets('submits the email, code and password, then shows success', (
    tester,
  ) async {
    final app = await _pump(tester);
    await _fill(tester);

    await tester.tap(authCta('Set new password'));
    await tester.pumpAndSettle();

    expect(app.auth.lastResetEmail, 'alice@example.com');
    expect(app.auth.lastResetCode, '720145');
    expect(find.text('Password updated'), findsOneWidget);
    expect(
      find.text(
        "Password updated. If you haven't verified your email, enter a "
        'verification code and choose your sign-in password to finish.',
      ),
      findsOneWidget,
    );
    expect(app.haptics, contains('HapticFeedbackType.mediumImpact'));

    await tester.tap(authCta('Sign in'));
    await tester.pumpAndSettle();
    expect(app.location, AppRoutes.signIn);
  });

  // ADR-051: a reset never verifies the email, so everyone is offered code
  // entry, and nothing signs in or carries the password over.
  testWidgets('success offers email verification to everyone', (tester) async {
    final app = await _pump(tester);
    await _fill(tester);
    await tester.tap(authCta('Set new password'));
    await tester.pumpAndSettle();

    expect(app.auth.loginCalls, 0);
    expect(app.auth.verifyCalls, 0);
    expect(find.text('Enter email code'), findsNothing);
    await tester.tap(find.widgetWithText(TextButton, 'Verify email'));
    await tester.pumpAndSettle();
    expect(app.location, '/verify-email?email=alice%40example.com');

    app.router.pop();
    await tester.pumpAndSettle();
    await expectOnePage(
      tester,
      app.router,
      find.widgetWithText(TextButton, 'Verify email'),
      '/verify-email?email=alice%40example.com',
    );
  });

  for (final submit in [true, false]) {
    testWidgets('no code or password is left after '
        '${submit ? 'success' : 'leaving'}', (tester) async {
      final app = await _pump(tester);
      await _fill(tester);
      final code = tester.widget<TextField>(authCodeInput).controller!;
      final password = tester
          .widget<TextField>(authField('New password'))
          .controller!;
      expect(password.text, isNotEmpty);
      if (submit) {
        await tester.tap(authCta('Set new password'));
      } else {
        app.router.pop();
      }
      await tester.pumpAndSettle();
      expect(code.text, isEmpty);
      expect(password.text, isEmpty);
    });
  }

  // Ported from screens_test "reset password shows busy while the call
  // runs".
  testWidgets('shows busy while the call runs', (tester) async {
    final auth = _SlowResetRepository();
    await _pump(tester, auth: auth);
    await _fill(tester);

    await tester.tap(authCta('Set new password'));
    await tester.pump();
    expect(find.byType(CircularProgressIndicator), findsWidgets);

    auth.resetGate.complete();
    await tester.pumpAndSettle();
  });

  testWidgets('invalid_code clears only the code and offers a new one', (
    tester,
  ) async {
    final app = await _pump(
      tester,
      auth: FakeAuthRepository()
        ..failures['reset'] = failure(RelayErrorCode.invalidCode),
    );
    await _fill(tester, code: '000000');

    await tester.tap(authCta('Set new password'));
    await tester.pumpAndSettle();

    expect(
      find.text("That code didn't work. Check it, or send a new one."),
      findsOneWidget,
    );
    expect(tester.widget<TextField>(authCodeInput).controller?.text, isEmpty);
    expect(
      tester.widget<TextField>(authField('New password')).controller?.text,
      'password123',
    );
    expect(app.haptics, contains('HapticFeedbackType.heavyImpact'));
    expect(find.textContaining('Resend code in'), findsOneWidget);

    await tester.pump(const Duration(seconds: 60));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Send a new code'));
    await tester.pumpAndSettle();
    expect(
      find.text('If that email needs a code, a new one is on its way.'),
      findsOneWidget,
    );
  });

  testWidgets('invalid_request asks for a valid password', (tester) async {
    await _pump(
      tester,
      auth: FakeAuthRepository()
        ..failures['reset'] = failure(RelayErrorCode.invalidRequest),
    );
    await _fill(tester);

    await tester.tap(authCta('Set new password'));
    await tester.pumpAndSettle();

    expect(find.text('Use at least 10 characters.'), findsOneWidget);
  });

  testWidgets('network names the saved server', (tester) async {
    await _pump(
      tester,
      auth: FakeAuthRepository()
        ..failures['reset'] = failure(RelayErrorCode.network),
    );
    await _fill(tester);

    await tester.tap(authCta('Set new password'));
    await tester.pumpAndSettle();

    expect(find.text(unreachableAtPhone), findsOneWidget);
  });

  testWidgets('the password rule follows the text', (tester) async {
    await _pump(tester);

    expect(find.byIcon(Icons.radio_button_unchecked_rounded), findsOneWidget);
    await tester.enterText(authField('New password'), 'password123');
    await tester.pumpAndSettle();
    expect(find.byIcon(Icons.check_circle_rounded), findsOneWidget);
  });

  testWidgets('without an email in the route it asks for one', (tester) async {
    final app = await _pump(tester, location: AppRoutes.resetPassword);

    expect(authField('Email'), findsOneWidget);
    await tester.enterText(authField('Email'), 'alice@example.com');
    await _fill(tester);
    await tester.tap(authCta('Set new password'));
    await tester.pumpAndSettle();

    expect(app.auth.lastResetEmail, 'alice@example.com');
  });

  // Regression (cubic P2, reset_password_screen.dart:55): a non-empty but
  // invalid ?email= used to hide the only editable email field, dead-ending
  // every resend and submission.
  testWidgets('an invalid email in the route asks again, prefilled', (
    tester,
  ) async {
    final app = await _pump(
      tester,
      location: '/reset-password?email=not-an-email',
    );

    expect(authField('Email'), findsOneWidget);
    expect(
      tester.widget<TextField>(authField('Email')).controller?.text,
      'not-an-email',
    );

    await tester.enterText(authField('Email'), 'alice@example.com');
    await _fill(tester);
    await tester.tap(authCta('Set new password'));
    await tester.pumpAndSettle();

    expect(app.auth.lastResetEmail, 'alice@example.com');
  });

  // Regression (cubic P2, reset_password_screen.dart:248): overlapping
  // verify/resend calls were silently rejected by the controller.
  testWidgets('the primary action is disabled while a resend runs', (
    tester,
  ) async {
    final auth = _SlowForgotRepository();
    await _pump(tester, auth: auth);
    await _fill(tester);
    await tester.pump(const Duration(seconds: 60));
    await tester.pumpAndSettle();

    await tester.tap(find.text('Resend code'));
    await tester.pump();

    expect(auth.forgotCalls, 1);
    expect(
      tester.widget<FilledButton>(authCta('Set new password')).onPressed,
      isNull,
    );

    auth.forgotGate.complete();
    await tester.pumpAndSettle();
  });

  testWidgets('the resend action is disabled while verification runs', (
    tester,
  ) async {
    final auth = _SlowResetRepository();
    await _pump(tester, auth: auth);
    await _fill(tester);
    await tester.pump(const Duration(seconds: 60));
    await tester.pumpAndSettle();

    await tester.tap(authCta('Set new password'));
    await tester.pump();

    expect(
      tester
          .widget<TextButton>(find.widgetWithText(TextButton, 'Resend code'))
          .onPressed,
      isNull,
    );

    auth.resetGate.complete();
    await tester.pumpAndSettle();
  });

  testWidgets('fits at 200% text in dark mode', (tester) async {
    tester.view.physicalSize = const Size(1080, 2400);
    tester.view.devicePixelRatio = 3;
    addTearDown(tester.view.reset);
    await _pump(
      tester,
      textScaler: doubleTextScaler,
      themeMode: ThemeMode.dark,
    );

    expect(tester.takeException(), isNull);
  });
}
