import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:relay/app/router/routes.dart';
import 'package:relay/core/errors/relay_failure.dart';
import 'package:relay/features/auth/presentation/screens/forgot_password_screen.dart';

import '../../../support/fakes.dart';
import '../../../support/pump.dart';
import 'auth_test_app.dart';

Future<AuthTestApp> _pump(
  WidgetTester tester, {
  FakeAuthRepository? auth,
  TextScaler textScaler = TextScaler.noScaling,
  ThemeMode themeMode = ThemeMode.light,
}) async {
  final app = AuthTestApp(auth: auth);
  await app.pump(
    tester,
    location: AppRoutes.signIn,
    textScaler: textScaler,
    themeMode: themeMode,
    screens: {
      AppRoutes.forgotPassword: (state) => const ForgotPasswordScreen(),
    },
  );
  app.router.pushNamed(AppRoutes.forgotPasswordName);
  await tester.pumpAndSettle();
  return app;
}

void main() {
  testWidgets('shows its copy and the email field', (tester) async {
    await _pump(tester);

    expect(find.text('Reset your password'), findsOneWidget);
    expect(
      find.text("Enter your account's email. We'll send a 6-digit code."),
      findsOneWidget,
    );
    expect(authField('Email'), findsOneWidget);
    expect(authCta('Send code'), findsOneWidget);
    expect(find.text('Step 1 of 2'), findsOneWidget);
    expect(find.bySemanticsLabel('Step 1 of 2'), findsOneWidget);
    expect(find.byTooltip('Back'), findsOneWidget);
    expect(find.text('Get a code by email'), findsOneWidget);
    expect(find.text('Enter the code and choose a new password'), findsOne);
  });

  testWidgets('the keyboard does not correct the email', (tester) async {
    await _pump(tester);

    final editable = tester.widget<EditableText>(
      find.descendant(
        of: authField('Email'),
        matching: find.byType(EditableText),
      ),
    );
    expect(editable.autocorrect, isFalse);
  });

  // Ported from screens_test "forgot password reports success and then the
  // failure": the network failure names the saved server, and success now
  // continues to Reset password with the email.
  testWidgets('reports the failure, then continues to reset on success', (
    tester,
  ) async {
    final auth = FakeAuthRepository()
      ..failures['forgot'] = failure(RelayErrorCode.network);
    final app = await _pump(tester, auth: auth);

    await tester.enterText(authField('Email'), 'alice@example.com');
    await tester.tap(authCta('Send code'));
    await tester.pumpAndSettle();
    expect(find.text(unreachableAtPhone), findsOneWidget);
    expect(app.location, AppRoutes.forgotPassword);

    auth.failures.remove('forgot');
    await tester.tap(authCta('Send code'));
    await tester.pumpAndSettle();
    expect(app.location, '/reset-password?email=alice%40example.com');

    app.router.pop();
    await tester.pumpAndSettle();
    expect(app.location, AppRoutes.signIn);
  });

  testWidgets('internal shows the generic text', (tester) async {
    await _pump(
      tester,
      auth: FakeAuthRepository()
        ..failures['forgot'] = failure(RelayErrorCode.internal),
    );

    await tester.enterText(authField('Email'), 'alice@example.com');
    await tester.tap(authCta('Send code'));
    await tester.pumpAndSettle();

    expect(
      find.text('Something went wrong on our side. Try again.'),
      findsOneWidget,
    );
  });

  testWidgets('invalid_request does not show password length error', (
    tester,
  ) async {
    await _pump(
      tester,
      auth: FakeAuthRepository()
        ..failures['forgot'] = failure(RelayErrorCode.invalidRequest),
    );

    await tester.enterText(authField('Email'), 'alice@example.com');
    await tester.tap(authCta('Send code'));
    await tester.pumpAndSettle();

    expect(find.text('Use at least 10 characters.'), findsNothing);
    expect(
      find.text(
        "Something in your details isn't right. Check them and try again.",
      ),
      findsOneWidget,
    );
  });

  // Ported from screens_test "forgot password rejects a malformed address
  // inline".
  testWidgets('rejects a malformed address inline', (tester) async {
    final app = await _pump(tester);

    await tester.enterText(authField('Email'), 'alice');
    await tester.tap(authCta('Send code'));
    await tester.pumpAndSettle();

    expect(
      find.text("That doesn't look like an email address."),
      findsOneWidget,
    );
    expect(app.location, AppRoutes.forgotPassword);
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
