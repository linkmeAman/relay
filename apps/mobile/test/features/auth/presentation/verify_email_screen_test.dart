import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:relay/app/router/routes.dart';
import 'package:relay/core/errors/relay_failure.dart';
import 'package:relay/features/auth/presentation/screens/verify_email_screen.dart';

import '../../../support/fakes.dart';
import '../../../support/pump.dart';
import 'auth_test_app.dart';

Future<AuthTestApp> _pump(
  WidgetTester tester, {
  FakeAuthRepository? auth,
  String location = AppRoutes.verifyEmail,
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
      AppRoutes.verifyEmail: (state) => VerifyEmailScreen(
        email: state.uri.queryParameters[AppRoutes.emailParam],
      ),
    },
  );
  return app;
}

void main() {
  testWidgets('shows its copy, the email field and Send me a code', (
    tester,
  ) async {
    await _pump(tester);

    expect(find.text('Verify your email'), findsOneWidget);
    expect(
      find.text(
        'Enter the email you signed up with and the 6-digit code we sent.',
      ),
      findsOneWidget,
    );
    expect(authField('Email'), findsOneWidget);
    expect(find.text('Send me a code'), findsOneWidget);
    expect(find.bySemanticsLabel('6-digit code'), findsOneWidget);
  });

  // Ported from screens_test "verify email and reset password prefill the
  // given email".
  testWidgets('prefills the email from the route', (tester) async {
    await _pump(tester, location: '/verify-email?email=alice@example.com');

    expect(
      tester.widget<TextField>(authField('Email')).controller?.text,
      'alice@example.com',
    );
  });

  // Ported from email_code_test "verify email submits the typed email and
  // six-digit code" and screens_test "verify email submits the six-digit
  // code and confirms": success now opens Sign in with the verified banner.
  testWidgets('a complete code submits and opens sign in verified', (
    tester,
  ) async {
    final app = await _pump(tester);

    await tester.enterText(authField('Email'), 'alice@example.com');
    await tester.enterText(authCodeInput, '483920');
    await tester.pumpAndSettle();

    expect(app.auth.verifyCalls, 1);
    expect(app.auth.lastVerifyEmail, 'alice@example.com');
    expect(app.auth.lastVerifyCode, '483920');
    expect(app.location, '/sign-in?verified=1');
    expect(app.haptics, contains('HapticFeedbackType.mediumImpact'));
  });

  testWidgets('an empty email gives the email error and sends nothing', (
    tester,
  ) async {
    final app = await _pump(tester);

    await tester.enterText(authCodeInput, '483920');
    await tester.pumpAndSettle();

    expect(
      find.text("That doesn't look like an email address."),
      findsOneWidget,
    );
    expect(app.auth.verifyCalls, 0);
  });

  testWidgets('invalid_code shows the error, clears, buzzes and refocuses', (
    tester,
  ) async {
    final app = await _pump(
      tester,
      auth: FakeAuthRepository()
        ..failures['verify'] = failure(RelayErrorCode.invalidCode),
      location: '/verify-email?email=alice@example.com',
    );

    await tester.enterText(authCodeInput, '000000');
    await tester.pumpAndSettle();

    expect(
      find.text("That code didn't work. Check it, or send a new one."),
      findsOneWidget,
    );
    expect(find.text('Send a new code'), findsOneWidget);
    expect(tester.widget<TextField>(authCodeInput).controller?.text, isEmpty);
    expect(tester.widget<TextField>(authCodeInput).focusNode?.hasFocus, isTrue);
    expect(app.haptics, contains('HapticFeedbackType.heavyImpact'));
  });

  // Ported from unreachable_server_test "verify email names the saved
  // address when unreachable".
  testWidgets('network names the saved address', (tester) async {
    await _pump(
      tester,
      auth: FakeAuthRepository()
        ..failures['verify'] = failure(RelayErrorCode.network),
      location: '/verify-email?email=alice@example.com',
    );

    await tester.enterText(authCodeInput, '483920');
    await tester.pumpAndSettle();

    expect(find.text(unreachableAtPhone), findsOneWidget);
    expect(find.widgetWithText(TextButton, 'Server'), findsOneWidget);
  });

  testWidgets('internal shows the generic text', (tester) async {
    await _pump(
      tester,
      auth: FakeAuthRepository()
        ..failures['verify'] = failure(RelayErrorCode.internal),
      location: '/verify-email?email=alice@example.com',
    );

    await tester.enterText(authCodeInput, '483920');
    await tester.pumpAndSettle();

    expect(
      find.text('Something went wrong on our side. Try again.'),
      findsOneWidget,
    );
  });

  testWidgets('Send me a code resends and starts the countdown', (
    tester,
  ) async {
    final app = await _pump(
      tester,
      location: '/verify-email?email=alice@example.com',
    );

    await tester.tap(find.text('Send me a code'));
    await tester.pumpAndSettle();

    expect(app.auth.resendCalls, 1);
    expect(app.auth.lastResendEmail, 'alice@example.com');
    expect(
      find.text('If that email needs a code, a new one is on its way.'),
      findsOneWidget,
    );
    expect(find.text('Resend code in 1:00'), findsOneWidget);
    await tester.pump(const Duration(seconds: 30));
    expect(find.text('Resend code in 0:30'), findsOneWidget);
    await tester.pump(const Duration(seconds: 30));
    await tester.pumpAndSettle();
    expect(find.text('Send me a code'), findsOneWidget);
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
