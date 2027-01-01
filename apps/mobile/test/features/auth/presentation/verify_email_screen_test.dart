import 'dart:async';

import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:relay/app/router/routes.dart';
import 'package:relay/core/errors/relay_failure.dart';
import 'package:relay/core/ui/components/relay_banner.dart';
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

const String _chosen = 'chosen password';
const String _submitLabel = 'Verify email and set password';
const String _withEmail = '/verify-email?email=alice@example.com';

Finder get _passwordField => authField('Choose your password');
TextEditingController _text(WidgetTester tester, Finder field) =>
    tester.widget<TextField>(field).controller!;
bool _focused(WidgetTester tester, Finder field) =>
    tester.widget<TextField>(field).focusNode!.hasFocus;
VoidCallback? _onSubmit(WidgetTester tester) =>
    tester.widget<FilledButton>(authCta(_submitLabel)).onPressed;

Future<void> _fill(
  WidgetTester tester, {
  String code = '483920',
  String password = _chosen,
}) async {
  await tester.enterText(authCodeInput, code);
  await tester.pumpAndSettle();
  await tester.enterText(_passwordField, password);
  await tester.pumpAndSettle();
}

void main() {
  testWidgets('shows its copy, the email field and Send me a code', (
    tester,
  ) async {
    await _pump(tester);

    expect(find.text('Verify your email'), findsOneWidget);
    expect(
      find.text(
        'Enter the email you signed up with and the 6-digit code we sent. '
        '$authCodeHelp',
      ),
      findsOneWidget,
    );
    expect(authField('Email'), findsOneWidget);
    expect(find.text('Send me a code'), findsOneWidget);
    expect(find.bySemanticsLabel('6-digit code'), findsOneWidget);
    expect(find.text(choosePasswordNote), findsOneWidget);
    expect(find.text(handleNotSecuredNote), findsOneWidget);
    expect(find.text('At least 10 characters'), findsOneWidget);
    expect(authField('Username'), findsNothing);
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

  testWidgets('the keyboard does not correct the email or a new username', (
    tester,
  ) async {
    await _pump(
      tester,
      auth: FakeAuthRepository()
        ..failures['verify'] = failure(RelayErrorCode.handleTaken),
      location: _withEmail,
    );

    bool autocorrect(String label) => tester
        .widget<EditableText>(
          find.descendant(
            of: authField(label),
            matching: find.byType(EditableText),
          ),
        )
        .autocorrect;

    expect(autocorrect('Email'), isFalse);
    await _fill(tester);
    await authTap(tester, authCta(_submitLabel));

    expect(authField('Username'), findsOneWidget);
    expect(autocorrect('Username'), isFalse);
  });

  // ADR-051 replaces the auto-submit: a complete code only moves on.
  testWidgets('the password starts blank and a complete code never submits', (
    tester,
  ) async {
    final app = await _pump(tester, location: _withEmail);

    expect(_text(tester, _passwordField).text, isEmpty);
    expect(tester.widget<TextField>(_passwordField).autofillHints, [
      AutofillHints.newPassword,
    ]);
    await tester.enterText(authCodeInput, '483920');
    await tester.pumpAndSettle();

    expect(_focused(tester, _passwordField), isTrue);
    expect(_onSubmit(tester), isNull);

    await tester.enterText(_passwordField, _chosen);
    await tester.testTextInput.receiveAction(TextInputAction.done);
    await tester.pumpAndSettle();
    expect(app.auth.verifyCalls, 0);
    expect(_onSubmit(tester), isNotNull);
  });

  // Ported from email_code_test "verify email submits the typed email and
  // six-digit code" and screens_test "verify email submits the six-digit
  // code and confirms": the button sends them with the chosen password.
  testWidgets('the button sends everything and opens sign in verified', (
    tester,
  ) async {
    final app = await _pump(tester);
    await tester.enterText(authField('Email'), 'alice@example.com');
    await _fill(tester);
    final code = _text(tester, authCodeInput);
    final password = _text(tester, _passwordField);

    await authTap(tester, authCta(_submitLabel));

    expect(app.auth.verifyCalls, 1);
    expect(app.auth.lastVerifyEmail, 'alice@example.com');
    expect(app.auth.lastVerifyCode, '483920');
    expect(app.auth.lastVerifyPassword, _chosen);
    // The screen knows no handle, so it sends none and never signs in.
    expect(app.auth.lastVerifyHandle, isNull);
    expect(app.auth.loginCalls, 0);
    expect(app.location, '/sign-in?verified=1');
    expect(app.haptics, contains('HapticFeedbackType.mediumImpact'));
    expect(code.text, isEmpty);
    expect(password.text, isEmpty);
    expect(finishedAutofill(tester), contains(true));
  });

  testWidgets('the password is sent as typed, never trimmed', (tester) async {
    final app = await _pump(tester, location: _withEmail);
    await _fill(tester, password: '  päss wörd  ');
    await authTap(tester, authCta(_submitLabel));

    expect(app.auth.lastVerifyPassword, '  päss wörd  ');
  });

  testWidgets('the button waits for a password the server would accept', (
    tester,
  ) async {
    await _pump(tester, location: _withEmail);

    await _fill(tester, password: 'a' * 9);
    expect(_onSubmit(tester), isNull);
    await tester.enterText(_passwordField, 'a' * 10);
    await tester.pumpAndSettle();
    expect(_onSubmit(tester), isNotNull);
    expect(find.byIcon(Icons.check_circle_rounded), findsOneWidget);
    // Counted in Unicode scalars: 128 emoji are 256 UTF-16 units.
    await tester.enterText(_passwordField, '🙂' * 128);
    await tester.pumpAndSettle();
    expect(_onSubmit(tester), isNotNull);
    await tester.enterText(_passwordField, 'a' * 129);
    await tester.pumpAndSettle();
    expect(_onSubmit(tester), isNull);
    expect(
      find.text("That's too long. Use 128 characters or fewer."),
      findsOneWidget,
    );
  });

  testWidgets('the show/hide control is labelled and reveals the password', (
    tester,
  ) async {
    await _pump(tester, location: _withEmail);

    expect(tester.widget<TextField>(_passwordField).obscureText, isTrue);
    await authTap(tester, find.byTooltip('Show password'));
    expect(tester.widget<TextField>(_passwordField).obscureText, isFalse);
    await authTap(tester, find.byTooltip('Hide password'));
    expect(tester.widget<TextField>(_passwordField).obscureText, isTrue);
  });

  testWidgets('handle_taken keeps everything and retries with a new handle', (
    tester,
  ) async {
    final app = await _pump(
      tester,
      auth: FakeAuthRepository()
        ..failures['verify'] = failure(RelayErrorCode.handleTaken),
      location: _withEmail,
    );
    await _fill(tester);
    await authTap(tester, authCta(_submitLabel));

    expect(find.text(verifyHandleTakenText), findsOneWidget);
    expect(_text(tester, authField('Username')).text, isEmpty);
    expect(_focused(tester, authField('Username')), isTrue);
    expect(_text(tester, authField('Email')).text, 'alice@example.com');
    expect(_text(tester, authCodeInput).text, '483920');
    expect(_text(tester, _passwordField).text, _chosen);
    expect(app.location, _withEmail);
    expect(_onSubmit(tester), isNull);

    app.auth.failures.clear();
    await tester.enterText(authField('Username'), '@Alice2');
    await tester.pumpAndSettle();
    await authTap(tester, authCta(_submitLabel));

    expect(app.auth.verifyCalls, 2);
    expect(app.auth.lastVerifyEmail, 'alice@example.com');
    expect(app.auth.lastVerifyCode, '483920');
    expect(app.auth.lastVerifyPassword, _chosen);
    expect(app.auth.lastVerifyHandle, 'alice2');
    expect(app.auth.loginCalls, 0);
    expect(app.location, '/sign-in?verified=1');
  });

  testWidgets('a retry may choose another password', (tester) async {
    final app = await _pump(
      tester,
      auth: FakeAuthRepository()
        ..failures['verify'] = failure(RelayErrorCode.handleTaken),
      location: _withEmail,
    );
    await _fill(tester);
    await authTap(tester, authCta(_submitLabel));
    app.auth.failures.clear();
    await tester.enterText(authField('Username'), 'alice2');
    await tester.enterText(_passwordField, 'another password');
    await tester.pumpAndSettle();
    await authTap(tester, authCta(_submitLabel));

    expect(app.auth.lastVerifyPassword, 'another password');
  });

  testWidgets('a handle conflict belongs to the normalized email', (
    tester,
  ) async {
    final app = await _pump(
      tester,
      auth: FakeAuthRepository()
        ..failures['verify'] = failure(RelayErrorCode.handleTaken),
      location: _withEmail,
    );
    await _fill(tester);
    await authTap(tester, authCta(_submitLabel));
    await tester.enterText(authField('Username'), 'alice2');
    await tester.enterText(authField('Email'), 'lice@example.com');
    await tester.pumpAndSettle();
    expect(authField('Username'), findsNothing);
    await tester.enterText(authField('Email'), 'Alice@example.com');
    await tester.pumpAndSettle();
    final replacement = _text(tester, authField('Username'));
    expect(replacement.text, 'alice2');
    expect(find.text(verifyHandleTakenText), findsOneWidget);
    await tester.enterText(authField('Email'), '  ALICE@example.com  ');
    await tester.pumpAndSettle();
    expect(replacement.text, 'alice2');
    expect(find.text(verifyHandleTakenText), findsOneWidget);

    await tester.enterText(authField('Email'), 'bob@example.com');
    await tester.pumpAndSettle();
    expect(authField('Username'), findsNothing);
    expect(replacement.text, 'alice2');
    expect(find.text(verifyHandleTakenText), findsNothing);
    await tester.enterText(authField('Email'), 'alice@example.com');
    await tester.pumpAndSettle();
    expect(_text(tester, authField('Username')).text, 'alice2');
    expect(find.text(verifyHandleTakenText), findsOneWidget);
    await tester.enterText(authField('Email'), 'bob@example.com');
    await tester.pumpAndSettle();
    await authTap(tester, authCta(_submitLabel));
    expect(app.auth.lastVerifyEmail, 'bob@example.com');
    expect(app.auth.lastVerifyHandle, isNull);
    expect(_text(tester, authField('Username')).text, isEmpty);
  });

  testWidgets('leaving clears the code and password and saves nothing', (
    tester,
  ) async {
    final app = await _pump(
      tester,
      auth: FakeAuthRepository()
        ..failures['verify'] = failure(RelayErrorCode.handleTaken),
      location: _withEmail,
    );
    await _fill(tester);
    await authTap(tester, authCta(_submitLabel));
    final texts = [
      _text(tester, authCodeInput),
      _text(tester, _passwordField),
      _text(tester, authField('Username')),
    ];
    expect(texts[1].text, _chosen);

    app.router.pop();
    await tester.pumpAndSettle();

    expect([for (final text in texts) text.text], ['', '', '']);
    expect(finishedAutofill(tester), isNot(contains(true)));
    expect(app.store.session, isNull);
    expect(app.store.writeCalls, 0);
  });

  testWidgets('leaving while the request runs signs nobody in', (tester) async {
    final gate = Completer<void>();
    final app = await _pump(
      tester,
      auth: FakeAuthRepository()..verifyGate = gate,
      location: _withEmail,
    );
    await _fill(tester);
    await tester.ensureVisible(authCta(_submitLabel));
    await tester.tap(authCta(_submitLabel));
    await tester.pump();
    app.router.pop();
    // Start the page transition, then let it finish; the spinner never settles.
    await tester.pump();
    await tester.pump(const Duration(seconds: 1));
    await tester.pump();
    expect(find.byType(VerifyEmailScreen), findsNothing);
    gate.complete();
    await tester.pumpAndSettle();

    expect(tester.takeException(), isNull);
    expect(app.auth.loginCalls, 0);
    expect(app.location, AppRoutes.welcome);
  });

  testWidgets('an empty email gives the email error and sends nothing', (
    tester,
  ) async {
    final app = await _pump(tester);

    await _fill(tester);
    await authTap(tester, authCta(_submitLabel));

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

    await _fill(tester, code: '000000');
    await authTap(tester, authCta(_submitLabel));

    expect(
      find.text("That code didn't work. Check it, or send a new one."),
      findsOneWidget,
    );
    expect(find.text('Send a new code'), findsOneWidget);
    expect(tester.widget<TextField>(authCodeInput).controller?.text, isEmpty);
    expect(tester.widget<TextField>(authCodeInput).focusNode?.hasFocus, isTrue);
    expect(_text(tester, _passwordField).text, _chosen);
    expect(_onSubmit(tester), isNull);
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

    await _fill(tester);
    await authTap(tester, authCta(_submitLabel));

    expect(find.text(unreachableAtPhone), findsOneWidget);
    // Nothing was decided, so the same values can be sent again.
    expect(_text(tester, authCodeInput).text, '483920');
    expect(_text(tester, _passwordField).text, _chosen);
    expect(_onSubmit(tester), isNotNull);
    expect(find.widgetWithText(TextButton, 'Server'), findsOneWidget);
  });

  testWidgets('internal shows the generic text', (tester) async {
    await _pump(
      tester,
      auth: FakeAuthRepository()
        ..failures['verify'] = failure(RelayErrorCode.internal),
      location: '/verify-email?email=alice@example.com',
    );

    await _fill(tester);
    await authTap(tester, authCta(_submitLabel));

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

    await authTap(tester, find.text('Send me a code'));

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

  testWidgets('a new code replaces the old one but not the password', (
    tester,
  ) async {
    final app = await _pump(tester, location: _withEmail);
    await _fill(tester);

    await authTap(tester, find.text('Send me a code'));

    expect(app.auth.resendCalls, 1);
    expect(_text(tester, authCodeInput).text, isEmpty);
    expect(_text(tester, _passwordField).text, _chosen);
    expect(_onSubmit(tester), isNull);
    expect(app.auth.verifyCalls, 0);
  });

  // Regression (codex, verify_email_screen.dart:135): the address could be
  // changed while its code was requested, so the message and the countdown
  // appeared for an address that got no code.
  testWidgets('the email and the button are locked while a code is requested', (
    tester,
  ) async {
    final gate = Completer<void>();
    final app = await _pump(
      tester,
      auth: FakeAuthRepository()..resendGate = gate,
      location: _withEmail,
    );
    await _fill(tester);
    bool? emailEnabled() =>
        tester.widget<TextField>(authField('Email')).enabled;
    expect(emailEnabled(), isTrue);
    expect(_onSubmit(tester), isNotNull);

    await tester.ensureVisible(find.text('Send me a code'));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Send me a code'));
    await tester.pump();

    expect(app.auth.lastResendEmail, 'alice@example.com');
    expect(emailEnabled(), isFalse);
    expect(_onSubmit(tester), isNull);
    expect(tester.widget<TextField>(authCodeInput).enabled, isFalse);

    gate.complete();
    await tester.pumpAndSettle();
    expect(emailEnabled(), isTrue);
  });

  testWidgets('a late answer keeps a code and password entered meanwhile', (
    tester,
  ) async {
    final gate = Completer<void>();
    await _pump(
      tester,
      auth: FakeAuthRepository()..resendGate = gate,
      location: _withEmail,
    );
    await _fill(tester);
    await tester.ensureVisible(find.text('Send me a code'));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Send me a code'));
    await tester.pump();

    // A paste that was already under way can still fill the locked field.
    _text(tester, authCodeInput).text = '111222';
    await tester.enterText(_passwordField, 'typed meanwhile');
    await tester.pump();
    gate.complete();
    await tester.pumpAndSettle();

    expect(_text(tester, authCodeInput).text, '111222');
    expect(_text(tester, _passwordField).text, 'typed meanwhile');
  });

  testWidgets('the countdown and message belong to the address asked for', (
    tester,
  ) async {
    final app = await _pump(tester, location: _withEmail);
    const sent = 'If that email needs a code, a new one is on its way.';
    await authTap(tester, find.text('Send me a code'));
    expect(find.text(sent), findsOneWidget);
    expect(find.textContaining('Resend code in'), findsOneWidget);

    // The server compares addresses without case or outer spaces.
    await tester.enterText(authField('Email'), ' Alice@Example.com ');
    await tester.pumpAndSettle();
    expect(find.text(sent), findsOneWidget);
    expect(find.textContaining('Resend code in'), findsOneWidget);

    await tester.enterText(authField('Email'), 'bob@example.com');
    await tester.pumpAndSettle();
    expect(find.text(sent), findsNothing);
    expect(find.textContaining('Resend code in'), findsNothing);

    await authTap(tester, find.text('Send me a code'));
    expect(app.auth.resendCalls, 2);
    expect(app.auth.lastResendEmail, 'bob@example.com');
    expect(find.text('Resend code in 1:00'), findsOneWidget);
  });

  // Regression: only the last address was remembered, so going back to an
  // earlier one offered a code the server's cooldown would not send.
  testWidgets('each address keeps its own countdown until it ends', (
    tester,
  ) async {
    final app = await _pump(tester, location: _withEmail);
    final clock = tester.binding.clock;
    final send = find.text('Send me a code');
    Future<DateTime> request() async {
      await tester.ensureVisible(send);
      await tester.pumpAndSettle();
      await tester.tap(send);
      await tester.pump();
      expect(find.text('Resend code in 1:00'), findsOneWidget);
      return clock.now();
    }

    Future<void> type(String email) async {
      await tester.enterText(authField('Email'), email);
      await tester.pump();
    }

    Future<void> pumpTo(DateTime start, int seconds) => tester.pump(
      start.add(Duration(seconds: seconds)).difference(clock.now()),
    );

    final alice = await request();
    await pumpTo(alice, 20);
    await type('bob@example.com');
    final bob = await request();
    expect(app.auth.resendCalls, 2);

    await pumpTo(alice, 30);
    await type(' Alice@Example.com ');
    expect(find.text('Resend code in 0:30'), findsOneWidget);
    expect(send, findsNothing);

    await pumpTo(bob, 15);
    await type('bob@example.com');
    expect(find.text('Resend code in 0:45'), findsOneWidget);

    await type('alice@example.com');
    await pumpTo(alice, 59);
    expect(find.text('Resend code in 0:01'), findsOneWidget);
    await pumpTo(alice, 60);
    expect(send, findsOneWidget);

    await type('bob@example.com');
    expect(send, findsNothing);
    await pumpTo(bob, 59);
    expect(find.text('Resend code in 0:01'), findsOneWidget);
    await pumpTo(bob, 60);
    expect(send, findsOneWidget);

    await type('alice@example.com');
    await request();
    expect(app.auth.resendCalls, 3);
    expect(app.auth.lastResendEmail, 'alice@example.com');
  });

  testWidgets('a failed resend keeps the code', (tester) async {
    await _pump(
      tester,
      auth: FakeAuthRepository()
        ..failures['resend'] = failure(RelayErrorCode.network),
      location: _withEmail,
    );
    await _fill(tester);

    await authTap(tester, find.text('Send me a code'));

    expect(_text(tester, authCodeInput).text, '483920');
  });

  for (final themeMode in [ThemeMode.light, ThemeMode.dark]) {
    testWidgets('the handle retry fits at 200% text and is accessible '
        '(${themeMode.name})', (tester) async {
      tester.view.physicalSize = const Size(360, 690);
      tester.view.devicePixelRatio = 1;
      addTearDown(tester.view.reset);
      final semantics = tester.ensureSemantics();
      await _pump(
        tester,
        auth: FakeAuthRepository()
          ..failures['verify'] = failure(RelayErrorCode.handleTaken),
        location: _withEmail,
        textScaler: doubleTextScaler,
        themeMode: themeMode,
      );
      await _fill(tester);
      await authTap(tester, authCta(_submitLabel));

      expect(find.text(verifyHandleTakenText), findsOneWidget);
      expect(tester.takeException(), isNull);
      for (final field in [find.byType(RelayBanner), _passwordField]) {
        await tester.ensureVisible(field);
        await tester.pumpAndSettle();
        await expectLater(tester, meetsGuideline(androidTapTargetGuideline));
        await expectLater(tester, meetsGuideline(iOSTapTargetGuideline));
        await expectLater(tester, meetsGuideline(labeledTapTargetGuideline));
        await expectLater(tester, meetsGuideline(textContrastGuideline));
      }
      semantics.dispose();
    });
  }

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
