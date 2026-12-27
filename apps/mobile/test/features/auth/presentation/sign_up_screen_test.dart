import 'package:relay/core/ui/theme/relay_look.dart';

import 'dart:async';

import 'package:flutter/services.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';
import 'package:relay/app/router/routes.dart';
import 'package:relay/core/errors/relay_failure.dart';
import 'package:relay/core/l10n/app_localizations.dart';
import 'package:relay/core/ui/components/relay_code_field.dart';
import 'package:relay/core/ui/motion/relay_motion.dart';
import 'package:relay/core/ui/theme/app_theme.dart';
import 'package:relay/features/auth/application/code_entry_controller.dart';
import 'package:relay/features/auth/application/session_controller.dart';
import 'package:relay/features/auth/application/session_state.dart';
import 'package:relay/features/auth/application/sign_up_controller.dart';
import 'package:relay/features/auth/data/auth_repository.dart';
import 'package:relay/features/auth/presentation/screens/sign_up_screen.dart';
import 'package:relay/features/auth/presentation/widgets/step_switcher.dart';
import 'package:relay/services/mail_app/mail_app_launcher.dart';
import 'package:relay/services/secure_storage/session_store.dart';

import '../../../support/fakes.dart';
import '../../../support/pump.dart';
import 'auth_test_app.dart'
    show
        authTap,
        authCodeHelp,
        choosePasswordNote,
        finishedAutofill,
        handleNotSecuredNote,
        verifyHandleTakenText;

/// The registration password, which verification must never use (ADR-051).
const String _password = 'correct horse battery';

/// The password chosen next to the code.
const String _chosen = 'a new passphrase';
const String _submitLabel = 'Verify email and set password';

class _MailApp implements MailAppLauncher {
  _MailApp({required this.available});

  final bool available;
  int opens = 0;

  @override
  Future<bool> isAvailable() async => available;

  @override
  Future<bool> open() async {
    opens += 1;
    return true;
  }
}

class _App {
  _App({FakeAuthRepository? auth, this.mailApp})
    : auth = auth ?? FakeAuthRepository();

  final FakeAuthRepository auth;
  final FakeSessionStore store = FakeSessionStore()
    ..serverUrl = 'http://192.168.1.20:8080';
  final MailAppLauncher? mailApp;
  late final ProviderContainer container;
  late final GoRouter router;
  final haptics = <String>[];
  String? clipboard;

  Future<void> pump(
    WidgetTester tester, {
    TextScaler textScaler = TextScaler.noScaling,
    // The code field's caret blinks while focused, so most tests run with
    // reduced motion to let pumpAndSettle finish; one test covers motion.
    bool disableAnimations = true,
    ThemeMode themeMode = ThemeMode.light,
  }) async {
    tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(
      SystemChannels.platform,
      (call) async {
        if (call.method == 'HapticFeedback.vibrate') {
          haptics.add(call.arguments as String);
        }
        if (call.method == 'Clipboard.getData') {
          return clipboard == null ? null : {'text': clipboard};
        }
        return null;
      },
    );
    addTearDown(
      () => tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(
        SystemChannels.platform,
        null,
      ),
    );
    container = ProviderContainer(
      overrides: [
        authRepositoryProvider.overrideWithValue(auth),
        sessionStoreProvider.overrideWithValue(store),
        if (mailApp != null)
          mailAppLauncherProvider.overrideWithValue(mailApp!),
      ],
    );
    addTearDown(container.dispose);
    final refresh = ValueNotifier<int>(0);
    addTearDown(refresh.dispose);
    container.listen(sessionControllerProvider, (_, _) => refresh.value++);
    Widget stub(String label) => Scaffold(body: Text(label));
    router = GoRouter(
      initialLocation: AppRoutes.welcome,
      refreshListenable: refresh,
      redirect: (context, state) =>
          container.read(sessionControllerProvider).status ==
              SessionStatus.signedIn
          ? AppRoutes.chats
          : null,
      routes: [
        GoRoute(
          path: AppRoutes.welcome,
          name: AppRoutes.welcomeName,
          builder: (context, state) => stub('welcome route'),
        ),
        GoRoute(
          path: AppRoutes.signUp,
          name: AppRoutes.signUpName,
          builder: (context, state) => const SignUpScreen(),
        ),
        GoRoute(
          path: AppRoutes.signIn,
          name: AppRoutes.signInName,
          builder: (context, state) => stub('sign-in route'),
        ),
        GoRoute(
          path: AppRoutes.chats,
          builder: (context, state) => stub('chats route'),
        ),
      ],
    );
    addTearDown(router.dispose);
    await tester.pumpWidget(
      UncontrolledProviderScope(
        container: container,
        child: MaterialApp.router(
          theme: AppTheme.forLook(RelayLook.fresh),
          darkTheme: AppTheme.forLook(RelayLook.pop),
          themeMode: themeMode,
          localizationsDelegates: AppLocalizations.localizationsDelegates,
          supportedLocales: AppLocalizations.supportedLocales,
          builder: (context, child) => MediaQuery(
            data: MediaQuery.of(context).copyWith(
              textScaler: textScaler,
              disableAnimations: disableAnimations,
            ),
            child: child!,
          ),
          routerConfig: router,
        ),
      ),
    );
    await tester.pumpAndSettle();
    router.pushNamed(AppRoutes.signUpName);
    await tester.pumpAndSettle();
  }

  SignUpState get state => container.read(signUpControllerProvider);
  String get location => router.state.uri.toString();
}

Finder _field(String label) => find.widgetWithText(TextField, label);
Finder _cta(String label) => find.widgetWithText(FilledButton, label);
Finder get _code => find.descendant(
  of: find.byType(RelayCodeField),
  matching: find.byType(TextField),
);

bool _enabled(WidgetTester tester, String label) =>
    tester.widget<FilledButton>(_cta(label)).onPressed != null;

Future<void> _type(WidgetTester tester, String label, String text) async {
  await tester.enterText(_field(label), text);
  await tester.pumpAndSettle();
}

Future<void> _tapCta(WidgetTester tester, String label) async {
  await tester.tap(_cta(label));
  await tester.pumpAndSettle();
}

Future<void> _toPassword(WidgetTester tester) async {
  await _type(tester, 'Username', 'alice');
  await _tapCta(tester, 'Next');
  await _type(tester, 'Email', 'alice@example.com');
  await _tapCta(tester, 'Next');
}

Future<void> _toCode(WidgetTester tester) async {
  await _toPassword(tester);
  await _type(tester, 'Password', _password);
  await _tapCta(tester, 'Create account');
}

TextEditingController _text(WidgetTester tester, Finder field) =>
    tester.widget<TextField>(field).controller!;

bool _focused(WidgetTester tester, Finder field) =>
    tester.widget<TextField>(field).focusNode!.hasFocus;

Future<void> _fillCode(WidgetTester tester, {String code = '483920'}) async {
  await tester.enterText(_code, code);
  await tester.pumpAndSettle();
  await _type(tester, 'Choose your password', _chosen);
}

/// Fills the code step and submits it with its one button.
Future<void> _verify(WidgetTester tester, {String code = '483920'}) async {
  await _fillCode(tester, code: code);
  await _tapCta(tester, _submitLabel);
}

void main() {
  group('form steps', () {
    testWidgets('step 1 shows its copy and progress; Next waits for a valid '
        'username', (tester) async {
      await _App().pump(tester);

      expect(find.text('Pick your username'), findsOneWidget);
      expect(
        find.text("Friends find you by it. It can't be changed later."),
        findsOneWidget,
      );
      expect(
        find.text('3–32 characters: letters, numbers and _'),
        findsOneWidget,
      );
      expect(find.bySemanticsLabel('Step 1 of 3'), findsOneWidget);
      // In words too, in one row with the back arrow.
      expect(
        tester.getCenter(find.text('Step 1 of 3')).dy,
        tester.getCenter(find.byTooltip('Back')).dy,
      );
      expect(find.byTooltip('Back'), findsOneWidget);
      expect(_enabled(tester, 'Next'), isFalse);

      await _type(tester, 'Username', 'alice');
      expect(_enabled(tester, 'Next'), isTrue);
    });

    testWidgets('the keyboard does not correct the username or email', (
      tester,
    ) async {
      await _App().pump(tester);

      bool autocorrect(String label) => tester
          .widget<EditableText>(
            find.descendant(
              of: _field(label),
              matching: find.byType(EditableText),
            ),
          )
          .autocorrect;

      expect(autocorrect('Username'), isFalse);
      await _type(tester, 'Username', 'alice');
      await _tapCta(tester, 'Next');
      expect(autocorrect('Email'), isFalse);
    });

    testWidgets('no error while typing; submit shows it; then it is live', (
      tester,
    ) async {
      await _App().pump(tester);
      const invalid = 'Use 3-32 lower-case letters, numbers or underscores.';

      await _type(tester, 'Username', 'al');
      expect(find.text(invalid), findsNothing);

      await tester.testTextInput.receiveAction(TextInputAction.next);
      await tester.pumpAndSettle();
      expect(find.text(invalid), findsOneWidget);

      await _type(tester, 'Username', 'alice');
      expect(find.text(invalid), findsNothing);
      await _type(tester, 'Username', 'a');
      expect(find.text(invalid), findsOneWidget);
    });

    testWidgets('losing focus shows the error', (tester) async {
      await _App().pump(tester);

      await _type(tester, 'Username', 'al');
      FocusManager.instance.primaryFocus?.unfocus();
      await tester.pumpAndSettle();

      expect(
        find.text('Use 3-32 lower-case letters, numbers or underscores.'),
        findsOneWidget,
      );
    });

    // Ported from screens_test "register refuses a handle the server would
    // reject" (input 'Al'): the field lower-cases it, then refuses it.
    testWidgets('a handle the server would reject is refused inline', (
      tester,
    ) async {
      final app = _App();
      await app.pump(tester);

      await _type(tester, 'Username', 'Al');
      expect(
        tester.widget<TextField>(_field('Username')).controller?.text,
        'al',
      );
      await tester.testTextInput.receiveAction(TextInputAction.next);
      await tester.pumpAndSettle();

      expect(
        find.text('Use 3-32 lower-case letters, numbers or underscores.'),
        findsWidgets,
      );
      expect(app.state.step, 1);
      expect(app.auth.registerCalls, 0);
    });

    // Ported from screens_test "register empty submit reports the fields
    // inline": an empty step is reported on submit and nothing is sent.
    testWidgets('submitting an empty step reports it inline', (tester) async {
      final app = _App();
      await app.pump(tester);

      await tester.showKeyboard(_field('Username'));
      await tester.testTextInput.receiveAction(TextInputAction.next);
      await tester.pumpAndSettle();

      expect(
        find.text('Use 3-32 lower-case letters, numbers or underscores.'),
        findsOneWidget,
      );
      expect(app.auth.registerCalls, 0);
    });

    testWidgets('step 2 validates the email like the server', (tester) async {
      await _App().pump(tester);
      await _type(tester, 'Username', 'alice');
      await _tapCta(tester, 'Next');

      expect(find.text("What's your email?"), findsOneWidget);
      expect(find.bySemanticsLabel('Step 2 of 3'), findsOneWidget);
      await _type(tester, 'Email', 'alice@example');
      expect(_enabled(tester, 'Next'), isFalse);
      await tester.testTextInput.receiveAction(TextInputAction.next);
      await tester.pumpAndSettle();
      expect(
        find.text("That doesn't look like an email address."),
        findsOneWidget,
      );
    });

    testWidgets('step 3 updates the length rule live', (tester) async {
      await _App().pump(tester);
      await _toPassword(tester);

      expect(find.text('Create a password'), findsOneWidget);
      expect(find.byIcon(Icons.radio_button_unchecked_rounded), findsOneWidget);
      expect(_enabled(tester, 'Create account'), isFalse);

      await _type(tester, 'Password', _password);
      expect(find.byIcon(Icons.check_circle_rounded), findsOneWidget);
      expect(_enabled(tester, 'Create account'), isTrue);

      await _type(tester, 'Password', 'a' * 129);
      expect(
        find.text("That's too long. Use 128 characters or fewer."),
        findsOneWidget,
      );
      expect(_enabled(tester, 'Create account'), isFalse);
      // Regression: a too-long password must not tick the length rule
      // (cubic P2, sign_up_screen.dart:263).
      expect(find.byIcon(Icons.check_circle_rounded), findsNothing);
    });

    // Regression: Back while register is running must not leave the screen
    // and abandon the request (cubic P1, sign_up_screen.dart:129).
    testWidgets('back is ignored while the account is being created', (
      tester,
    ) async {
      final gate = Completer<void>();
      final auth = FakeAuthRepository()..registerGate = gate;
      final app = _App(auth: auth);
      await app.pump(tester);
      await _toPassword(tester);
      await _type(tester, 'Password', _password);

      await tester.tap(_cta('Create account'));
      await tester.pump();
      await tester.tap(find.byTooltip('Back'));
      // The busy spinner never settles while the request is held, so pump a
      // fixed time instead of waiting for the frame queue to empty.
      await tester.pump(const Duration(milliseconds: 300));

      expect(app.location, AppRoutes.signUp);
      expect(app.state.step, 3);
      gate.complete();
      await tester.pumpAndSettle();
    });

    testWidgets('back moves between steps and keeps the values', (
      tester,
    ) async {
      final app = _App();
      await app.pump(tester);
      await _toPassword(tester);

      await tester.tap(find.byTooltip('Back'));
      await tester.pumpAndSettle();
      expect(app.state.step, 2);
      expect(
        tester.widget<TextField>(_field('Email')).controller?.text,
        'alice@example.com',
      );

      await tester.binding.handlePopRoute();
      await tester.pumpAndSettle();
      expect(app.state.step, 1);
      expect(app.location, AppRoutes.signUp);

      await tester.tap(find.byTooltip('Back'));
      await tester.pumpAndSettle();
      expect(app.location, AppRoutes.welcome);
    });

    testWidgets('handle_taken returns to step 1 with the error', (
      tester,
    ) async {
      final app = _App(
        auth: FakeAuthRepository()
          ..failures['register'] = failure(RelayErrorCode.handleTaken),
      );
      await app.pump(tester);
      await _toCode(tester);

      expect(app.state.step, 1);
      expect(find.text('@alice is taken. Try another.'), findsOneWidget);

      await _type(tester, 'Username', 'alice2');
      expect(find.text('@alice is taken. Try another.'), findsNothing);
    });

    // Ported from unreachable_server_test "register names the typed address
    // when the server is unreachable": now the saved address, plus a
    // "Server" action (design/13 §4.3).
    testWidgets('network names the saved address and offers Server', (
      tester,
    ) async {
      final app = _App(
        auth: FakeAuthRepository()
          ..failures['register'] = failure(RelayErrorCode.network),
      );
      await app.pump(tester);
      await _toCode(tester);

      expect(
        find.text(
          "Can't reach the server at http://192.168.1.20:8080. "
          "Check the address and that you're on the same Wi-Fi.",
        ),
        findsOneWidget,
      );
      expect(app.state.step, 3);
      await tester.tap(find.widgetWithText(TextButton, 'Server'));
      await tester.pumpAndSettle();
      expect(_field('Server address'), findsOneWidget);
    });

    testWidgets('invalid_request and internal show their banners', (
      tester,
    ) async {
      final auth = FakeAuthRepository()
        ..failures['register'] = failure(RelayErrorCode.invalidRequest);
      await _App(auth: auth).pump(tester);
      await _toCode(tester);
      expect(
        find.text(
          "Something in your details isn't right. Check them and try again.",
        ),
        findsOneWidget,
      );

      auth.failures['register'] = failure(RelayErrorCode.internal);
      await _tapCta(tester, 'Create account');
      expect(
        find.text('Something went wrong on our side. Try again.'),
        findsOneWidget,
      );
    });
  });

  group('code step', () {
    // Ported from screens_test "register success continues to the
    // check-email step" and "check email screen shows the address it was
    // given", and register_server_address_test "register saves the typed
    // address and registers against it": the code step replaces check
    // email on the same route, and registration uses the saved server.
    testWidgets('register success shows the code step on the same route', (
      tester,
    ) async {
      final app = _App();
      await app.pump(tester);
      await _toCode(tester);

      expect(find.text('Check your inbox'), findsOneWidget);
      expect(
        find.text(
          'Enter the 6-digit code we sent to a•••@example.com. $authCodeHelp',
        ),
        findsOneWidget,
      );
      expect(find.bySemanticsLabel(RegExp('Step 1 of 3')), findsNothing);
      expect(app.location, AppRoutes.signUp);
      expect(app.auth.registerCalls, 1);
      expect(app.auth.lastServerUrl, 'http://192.168.1.20:8080');
    });

    testWidgets('the password starts blank after the registration one is '
        'cleared', (tester) async {
      final app = _App();
      await app.pump(tester);
      await _toPassword(tester);
      await _type(tester, 'Password', _password);
      final registration = _text(tester, _field('Password'));
      await _tapCta(tester, 'Create account');

      expect(app.auth.lastRegisterPassword, _password);
      expect(registration.text, isEmpty);
      final chosen = tester.widget<TextField>(_field('Choose your password'));
      expect(chosen.controller?.text, isEmpty);
      expect(chosen.autofillHints, [AutofillHints.newPassword]);
      expect(chosen.obscureText, isTrue);
      // The password manager is told to forget the provisional password.
      expect(finishedAutofill(tester), isNot(contains(true)));
      expect(find.text(choosePasswordNote), findsOneWidget);
      expect(find.text(handleNotSecuredNote), findsOneWidget);
      expect(find.text('At least 10 characters'), findsOneWidget);
    });

    // ADR-051 replaces the auto-submit: a complete code only moves on.
    testWidgets('a complete code focuses the password and never submits', (
      tester,
    ) async {
      final app = _App();
      await app.pump(tester);
      await _toCode(tester);

      await tester.enterText(_code, '483920');
      await tester.pumpAndSettle();
      expect(_focused(tester, _field('Choose your password')), isTrue);
      expect(_enabled(tester, _submitLabel), isFalse);

      await _type(tester, 'Choose your password', _chosen);
      await tester.testTextInput.receiveAction(TextInputAction.done);
      await tester.pumpAndSettle();
      expect(app.auth.verifyCalls, 0);
      expect(_enabled(tester, _submitLabel), isTrue);
    });

    // A duplicate-email sign-up leaves another handle stored on the server,
    // so the first request already names the selected one (ADR-051).
    testWidgets('the first request sends the selected handle and the chosen '
        'password', (tester) async {
      final app = _App(
        auth: FakeAuthRepository()
          ..failures['login'] = failure(RelayErrorCode.network),
      );
      await app.pump(tester);
      await _toCode(tester);
      await _verify(tester);
      await tester.pump(SignUpScreen.verifiedHold);
      await tester.pumpAndSettle();

      expect(app.auth.verifyCalls, 1);
      expect(app.auth.lastVerifyEmail, 'alice@example.com');
      expect(app.auth.lastVerifyCode, '483920');
      expect(app.auth.lastVerifyPassword, _chosen);
      expect(app.auth.lastVerifyHandle, 'alice');
    });

    testWidgets('the show/hide control is labelled and reveals the password', (
      tester,
    ) async {
      await _App().pump(tester);
      await _toCode(tester);

      await authTap(tester, find.byTooltip('Show password'));
      expect(
        tester.widget<TextField>(_field('Choose your password')).obscureText,
        isFalse,
      );
      expect(find.byTooltip('Hide password'), findsOneWidget);
    });

    testWidgets('handle_taken keeps everything and retries with a new handle', (
      tester,
    ) async {
      final app = _App(
        auth: FakeAuthRepository()
          ..failures['verify'] = failure(RelayErrorCode.handleTaken),
      );
      await app.pump(tester);
      await _toCode(tester);
      await _verify(tester);

      expect(find.text(verifyHandleTakenText), findsOneWidget);
      expect(app.state.phase, SignUpPhase.code);
      expect(_text(tester, _field('Username')).text, isEmpty);
      expect(_focused(tester, _field('Username')), isTrue);
      expect(_text(tester, _code).text, '483920');
      expect(_text(tester, _field('Choose your password')).text, _chosen);
      expect(_enabled(tester, _submitLabel), isFalse);
      expect(app.location, AppRoutes.signUp);
      expect(app.auth.loginCalls, 0);

      app.auth.failures.clear();
      await _type(tester, 'Username', 'alice2');
      await _tapCta(tester, _submitLabel);
      await tester.pump(SignUpScreen.verifiedHold);
      await tester.pumpAndSettle();

      expect(app.auth.verifyCalls, 2);
      expect(app.auth.lastVerifyEmail, 'alice@example.com');
      expect(app.auth.lastVerifyCode, '483920');
      expect(app.auth.lastVerifyPassword, _chosen);
      expect(app.auth.lastVerifyHandle, 'alice2');
      expect(app.auth.loginCalls, 1);
      expect(app.auth.lastLoginHandle, 'alice2');
      expect(app.auth.lastLoginPassword, _chosen);
      expect(app.location, AppRoutes.chats);
    });

    testWidgets('an expired code after handle_taken keeps the new handle', (
      tester,
    ) async {
      final app = _App(
        auth: FakeAuthRepository()
          ..failures['verify'] = failure(RelayErrorCode.handleTaken),
      );
      await app.pump(tester);
      await _toCode(tester);
      await _verify(tester);
      app.auth.failures['verify'] = failure(RelayErrorCode.invalidCode);
      await _type(tester, 'Username', 'alice2');
      await _tapCta(tester, _submitLabel);

      expect(
        find.text("That code didn't work. Check it, or send a new one."),
        findsOneWidget,
      );
      expect(_text(tester, _code).text, isEmpty);
      expect(_text(tester, _field('Choose your password')).text, _chosen);

      await tester.pump(const Duration(seconds: 60));
      await tester.pumpAndSettle();
      await authTap(tester, find.text('Send a new code'));
      expect(app.auth.resendCalls, 1);
      expect(_text(tester, _field('Username')).text, 'alice2');

      // The snackbar covers the pinned button for a few seconds.
      await tester.pump(const Duration(seconds: 5));
      await tester.pumpAndSettle();
      app.auth.failures['verify'] = failure(RelayErrorCode.network);
      await tester.enterText(_code, '111111');
      await tester.pumpAndSettle();
      await _tapCta(tester, _submitLabel);
      expect(app.auth.lastVerifyCode, '111111');
      expect(app.auth.lastVerifyHandle, 'alice2');
      expect(app.auth.lastVerifyPassword, _chosen);
    });

    testWidgets('invalid_code shows the error, buzzes, clears and refocuses', (
      tester,
    ) async {
      final app = _App(
        auth: FakeAuthRepository()
          ..failures['verify'] = failure(RelayErrorCode.invalidCode),
      );
      await app.pump(tester);
      await _toCode(tester);

      await _verify(tester, code: '000000');

      expect(
        find.text("That code didn't work. Check it, or send a new one."),
        findsOneWidget,
      );
      expect(app.haptics, contains('HapticFeedbackType.heavyImpact'));
      expect(tester.widget<TextField>(_code).controller?.text, isEmpty);
      expect(tester.widget<TextField>(_code).focusNode?.hasFocus, isTrue);
    });

    testWidgets('after invalid_code, Send a new code follows the countdown', (
      tester,
    ) async {
      final app = _App(
        auth: FakeAuthRepository()
          ..failures['verify'] = failure(RelayErrorCode.invalidCode),
      );
      await app.pump(tester);
      await _toCode(tester);
      await _verify(tester, code: '000000');

      expect(find.textContaining('Resend code in'), findsOneWidget);
      expect(find.text('Send a new code'), findsNothing);

      await tester.pump(const Duration(seconds: 60));
      await tester.pumpAndSettle();
      expect(find.text('Send a new code'), findsOneWidget);

      await authTap(tester, find.text('Send a new code'));
      expect(app.auth.resendCalls, 1);
      expect(find.text('Resend code in 1:00'), findsOneWidget);
    });

    testWidgets('the resend countdown runs from 1:00 and then resends', (
      tester,
    ) async {
      final app = _App();
      await app.pump(tester);
      await _toCode(tester);

      expect(find.text('Resend code in 1:00'), findsOneWidget);
      await tester.pump(const Duration(seconds: 1));
      expect(find.text('Resend code in 0:59'), findsOneWidget);
      await tester.pump(const Duration(seconds: 59));
      await tester.pumpAndSettle();
      expect(find.textContaining('Resend code in'), findsNothing);

      await _fillCode(tester);
      await authTap(tester, find.text('Resend code'));
      expect(app.auth.resendCalls, 1);
      // The new code replaces the old one; the password stays (ADR-051).
      expect(_text(tester, _code).text, isEmpty);
      expect(_text(tester, _field('Choose your password')).text, _chosen);
      expect(app.auth.lastResendEmail, 'alice@example.com');
      expect(
        find.text('If that email needs a code, a new one is on its way.'),
        findsOneWidget,
      );
      expect(find.text('Resend code in 1:00'), findsOneWidget);
    });

    // Regression (cubic P2, sign_up_code_step.dart:155): during a resend,
    // verify() rejects calls, so Entry, Paste and Verify must be disabled
    // instead of dropping a completed code.
    testWidgets('code entry, Paste and Verify are disabled while resending', (
      tester,
    ) async {
      final auth = FakeAuthRepository()..resendGate = Completer<void>();
      final app = _App(auth: auth);
      await app.pump(tester);
      await _toCode(tester);
      await _type(tester, 'Choose your password', _chosen);
      await tester.pump(const Duration(seconds: 60));
      await tester.pumpAndSettle();

      await tester.ensureVisible(find.text('Resend code'));
      await tester.pumpAndSettle();
      await tester.tap(find.text('Resend code'));
      await tester.pump();

      // A completed code set now would be dropped by verify() while the
      // resend runs; the controls must already refuse it.
      tester.widget<TextField>(_code).controller!.text = '123456';
      await tester.pump();

      expect(tester.widget<TextField>(_code).enabled, isFalse);
      expect(
        tester
            .widget<FilledButton>(find.widgetWithText(FilledButton, 'Paste'))
            .onPressed,
        isNull,
      );
      expect(_enabled(tester, _submitLabel), isFalse);

      // The late answer must not clear what was entered meanwhile.
      await tester.enterText(_field('Choose your password'), 'typed meanwhile');
      await tester.pump();
      auth.resendGate!.complete();
      await tester.pumpAndSettle();
      expect(auth.resendCalls, 1);
      expect(_text(tester, _code).text, '123456');
      expect(
        _text(tester, _field('Choose your password')).text,
        'typed meanwhile',
      );
    });

    // ADR-051 replaces "fills and submits": pasting only moves on.
    testWidgets('Paste fills six digits and focuses the password', (
      tester,
    ) async {
      final app = _App();
      await app.pump(tester);
      await _toCode(tester);

      // The second paste replaces a complete code.
      for (final code in ['482 913', '111 222']) {
        app.clipboard = 'Your Relay code: $code';
        FocusManager.instance.primaryFocus?.unfocus();
        await authTap(tester, find.text('Paste'));

        expect(_text(tester, _code).text, code.replaceAll(' ', ''));
        expect(_focused(tester, _field('Choose your password')), isTrue);
      }
      expect(app.auth.verifyCalls, 0);
    });

    testWidgets('Paste without a code says so and submits nothing', (
      tester,
    ) async {
      final app = _App();
      await app.pump(tester);
      await _toCode(tester);
      app.clipboard = 'hello 12';

      await authTap(tester, find.text('Paste'));

      expect(find.text('No code found on the clipboard.'), findsOneWidget);
      expect(app.auth.verifyCalls, 0);
    });

    testWidgets('Open email app is hidden when unavailable', (tester) async {
      await _App(mailApp: _MailApp(available: false)).pump(tester);
      await _toCode(tester);

      expect(find.text('Open email app'), findsNothing);
    });

    testWidgets('Open email app opens the launcher when available', (
      tester,
    ) async {
      final mail = _MailApp(available: true);
      await _App(mailApp: mail).pump(tester);
      await _toCode(tester);

      await authTap(tester, find.text('Open email app'));
      expect(mail.opens, 1);
    });

    testWidgets('back on the code step asks before leaving to welcome', (
      tester,
    ) async {
      final app = _App();
      await app.pump(tester);
      await _toCode(tester);

      await tester.binding.handlePopRoute();
      await tester.pumpAndSettle();
      expect(find.text('Verify later?'), findsOneWidget);
      await tester.tap(find.text('Stay'));
      await tester.pumpAndSettle();
      expect(find.text('Check your inbox'), findsOneWidget);

      await tester.tap(find.byTooltip('Back'));
      await tester.pumpAndSettle();
      expect(
        find.text(
          'You can enter a code and choose your sign-in password later from '
          'Sign in. Your username is secured only after verification.',
        ),
        findsOneWidget,
      );
      await tester.tap(find.text('Verify later'));
      await tester.pumpAndSettle();
      expect(app.location, AppRoutes.welcome);
    });

    testWidgets('Start over confirms, then returns to an empty step 1', (
      tester,
    ) async {
      final app = _App();
      await app.pump(tester);
      await _toCode(tester);
      await _fillCode(tester);
      final secrets = [
        _text(tester, _code),
        _text(tester, _field('Choose your password')),
      ];

      await authTap(tester, find.text('Wrong email? Start over'));
      expect(
        find.descendant(
          of: find.byType(AlertDialog),
          matching: find.text(handleNotSecuredNote),
        ),
        findsOneWidget,
      );
      await tester.tap(find.widgetWithText(TextButton, 'Start over'));
      await tester.pumpAndSettle();

      expect(app.state.step, 1);
      expect(app.state.phase, SignUpPhase.form);
      expect(tester.widget<TextField>(_field('Username')).controller?.text, '');
      expect([for (final secret in secrets) secret.text], ['', '']);
    });

    testWidgets('leaving after handle_taken clears the code and passwords', (
      tester,
    ) async {
      final app = _App(
        auth: FakeAuthRepository()
          ..failures['verify'] = failure(RelayErrorCode.handleTaken),
      );
      await app.pump(tester);
      await _toCode(tester);
      await _verify(tester);
      final secrets = [
        _text(tester, _code),
        _text(tester, _field('Choose your password')),
      ];
      expect(secrets.last.text, _chosen);

      await tester.tap(find.byTooltip('Back'));
      await tester.pumpAndSettle();
      await tester.tap(find.text('Verify later'));
      await tester.pumpAndSettle();

      expect(app.location, AppRoutes.welcome);
      expect([for (final secret in secrets) secret.text], ['', '']);
      expect(finishedAutofill(tester), isNot(contains(true)));
      expect(app.store.session, isNull);
      expect(app.store.writeCalls, 0);
    });
  });

  group('verified', () {
    testWidgets('success signs in and the guard leaves for chats', (
      tester,
    ) async {
      final app = _App();
      await app.pump(tester);
      await _toCode(tester);

      await _fillCode(tester);
      final secrets = [
        _text(tester, _code),
        _text(tester, _field('Choose your password')),
      ];
      await tester.tap(_cta(_submitLabel));
      await tester.pump();
      await tester.pump();
      expect(find.text("You're verified."), findsOneWidget);
      expect([for (final secret in secrets) secret.text], ['', '']);
      expect(finishedAutofill(tester), contains(true));
      expect(app.haptics, contains('HapticFeedbackType.mediumImpact'));
      expect(app.location, AppRoutes.signUp);
      expect(app.auth.loginCalls, 0);

      await tester.pump(SignUpScreen.verifiedHold);
      await tester.pumpAndSettle();
      expect(app.auth.loginCalls, 1);
      expect(app.auth.lastLoginHandle, 'alice');
      expect(app.auth.lastLoginPassword, _chosen);
      expect(app.store.session, isNotNull);
      expect(app.location, AppRoutes.chats);
    });

    testWidgets('auto sign-in failure goes to sign in with the banner flag', (
      tester,
    ) async {
      final app = _App(
        auth: FakeAuthRepository()
          ..failures['login'] = failure(RelayErrorCode.network),
      );
      await app.pump(tester);
      await _toCode(tester);

      await _verify(tester);
      await tester.pump(SignUpScreen.verifiedHold);
      await tester.pumpAndSettle();

      expect(app.location, '/sign-in?handle=alice&verified=1');
      expect(app.location, isNot(contains(_password)));
      expect(app.location, isNot(contains(_chosen)));
    });

    testWidgets('the fallback to sign in names the handle that was sent', (
      tester,
    ) async {
      final app = _App(
        auth: FakeAuthRepository()
          ..failures['verify'] = failure(RelayErrorCode.handleTaken)
          ..failures['login'] = failure(RelayErrorCode.network),
      );
      await app.pump(tester);
      await _toCode(tester);
      await _verify(tester);
      app.auth.failures.remove('verify');
      await _type(tester, 'Username', 'alice2');
      await _tapCta(tester, _submitLabel);
      await tester.pump(SignUpScreen.verifiedHold);
      await tester.pumpAndSettle();

      expect(app.location, '/sign-in?handle=alice2&verified=1');
    });

    testWidgets('the password never appears in provider state', (tester) async {
      final app = _App();
      await app.pump(tester);
      await _toCode(tester);
      app.auth.failures['verify'] = failure(RelayErrorCode.handleTaken);
      await _verify(tester);

      final state = app.state;
      final entry = app.container.read(
        codeEntryControllerProvider(CodePurpose.verifyEmail),
      );
      for (final secret in [_password, _chosen, '483920']) {
        expect(state.toString(), isNot(contains(secret)));
        expect(state.handle, isNot(contains(secret)));
        expect(state.email, isNot(contains(secret)));
        expect('$entry ${entry.failure}', isNot(contains(secret)));
        expect(entry.failure?.message, isNot(contains(secret)));
        expect(app.location, isNot(contains(secret)));
      }
    });

    testWidgets('nothing secret is logged', (tester) async {
      final lines = <String>[];
      final original = debugPrint;
      debugPrint = (message, {wrapWidth}) => lines.add(message ?? '');
      try {
        final app = _App(
          auth: FakeAuthRepository()
            ..failures['login'] = failure(RelayErrorCode.network),
        );
        await app.pump(tester);
        await _toCode(tester);
        await _verify(tester);
        await tester.pump(SignUpScreen.verifiedHold);
        await tester.pumpAndSettle();
      } finally {
        debugPrint = original;
      }

      for (final secret in [_password, _chosen, '483920']) {
        expect(lines.join('\n'), isNot(contains(secret)));
      }
    });
  });

  group('accessibility', () {
    for (final step in [1, 2, 3, 4, 5]) {
      testWidgets('step $step fits at 200% text in dark mode', (tester) async {
        tester.view.physicalSize = const Size(1080, 2400);
        tester.view.devicePixelRatio = 3;
        addTearDown(tester.view.reset);
        // Step 5 is the code step asking for another handle.
        await _App(
          auth: FakeAuthRepository()
            ..failures['verify'] = failure(RelayErrorCode.handleTaken),
        ).pump(tester, textScaler: doubleTextScaler, themeMode: ThemeMode.dark);
        if (step >= 2) {
          await _type(tester, 'Username', 'alice');
          await _tapCta(tester, 'Next');
        }
        if (step >= 3) {
          await _type(tester, 'Email', 'alice@example.com');
          await _tapCta(tester, 'Next');
        }
        if (step >= 4) {
          await _type(tester, 'Password', _password);
          await _tapCta(tester, 'Create account');
          expect(find.text('Check your inbox'), findsOneWidget);
        }
        if (step >= 5) {
          await _verify(tester);
          expect(find.text(verifyHandleTakenText), findsOneWidget);
        }

        expect(tester.takeException(), isNull);
      });
    }

    for (final themeMode in [ThemeMode.light, ThemeMode.dark]) {
      testWidgets('the code step meets the accessibility guidelines '
          '(${themeMode.name})', (tester) async {
        // Tall enough that nothing is cut off by the scroll view's edge.
        tester.view.physicalSize = const Size(440, 1400);
        tester.view.devicePixelRatio = 1;
        addTearDown(tester.view.reset);
        final semantics = tester.ensureSemantics();
        await _App(
          auth: FakeAuthRepository()
            ..failures['verify'] = failure(RelayErrorCode.handleTaken),
        ).pump(tester, themeMode: themeMode);
        await _toCode(tester);
        await _verify(tester);

        expect(find.text(verifyHandleTakenText).hitTestable(), findsOneWidget);
        expect(
          find.text('Wrong email? Start over').hitTestable(),
          findsOneWidget,
        );
        await expectLater(tester, meetsGuideline(androidTapTargetGuideline));
        await expectLater(tester, meetsGuideline(iOSTapTargetGuideline));
        await expectLater(tester, meetsGuideline(labeledTapTargetGuideline));
        await expectLater(tester, meetsGuideline(textContrastGuideline));
        semantics.dispose();
      });
    }

    testWidgets('with motion on, a step change animates', (tester) async {
      await _App().pump(tester, disableAnimations: false);
      await _type(tester, 'Username', 'alice');

      await tester.tap(_cta('Next'));
      await tester.pump();
      await tester.pump(const Duration(milliseconds: 50));

      expect(tester.hasRunningAnimations, isTrue);
      await tester.pumpAndSettle();
      expect(find.text("What's your email?"), findsOneWidget);
    });

    testWidgets('reduced motion swaps steps without animating', (tester) async {
      await _App().pump(tester, disableAnimations: true);
      await _type(tester, 'Username', 'alice');

      await tester.tap(_cta('Next'));
      await tester.pump();
      // At most a short fade, never the slide (design/10 §9).
      expect(
        find.descendant(
          of: find.byType(StepSwitcher),
          matching: find.byWidgetPredicate(
            (widget) =>
                widget is Transform && widget.transform.getTranslation().x != 0,
          ),
        ),
        findsNothing,
      );
      expect(
        tester
            .widget<AnimatedSwitcher>(
              find.descendant(
                of: find.byType(StepSwitcher),
                matching: find.byType(AnimatedSwitcher),
              ),
            )
            .duration,
        lessThanOrEqualTo(RelayMotion.short),
      );
      await tester.pumpAndSettle();

      expect(find.text("What's your email?"), findsOneWidget);
      expect(find.text('Pick your username'), findsNothing);
    });
  });
}
