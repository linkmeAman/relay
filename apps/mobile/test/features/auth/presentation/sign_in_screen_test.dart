import 'package:relay/core/ui/theme/relay_look.dart';

import 'dart:async';

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';
import 'package:relay/app/router/routes.dart';
import 'package:relay/core/errors/relay_failure.dart';
import 'package:relay/core/l10n/app_localizations.dart';
import 'package:relay/core/ui/components/relay_banner.dart';
import 'package:relay/core/ui/components/relay_code_field.dart';
import 'package:relay/core/ui/theme/app_theme.dart';
import 'package:relay/features/auth/application/session_controller.dart';
import 'package:relay/features/auth/application/session_state.dart';
import 'package:relay/features/auth/data/auth_repository.dart';
import 'package:relay/features/auth/presentation/screens/sign_in_screen.dart';
import 'package:relay/features/auth/presentation/screens/verify_email_screen.dart';
import 'package:relay/features/auth/presentation/widgets/server_sheet.dart';
import 'package:relay/services/secure_storage/session_store.dart';

import '../../../support/fakes.dart';
import '../../../support/one_page.dart';
import '../../../support/pump.dart';

class _App {
  _App({FakeAuthRepository? auth, FakeSessionStore? store, this.session})
    : auth = auth ?? FakeAuthRepository(),
      store = store ?? FakeSessionStore();

  final FakeAuthRepository auth;
  final FakeSessionStore store;
  final SessionController Function()? session;
  late final GoRouter router;

  Future<void> pump(
    WidgetTester tester, {
    String location = AppRoutes.signIn,
    TextScaler textScaler = TextScaler.noScaling,
    ThemeMode themeMode = ThemeMode.light,
  }) async {
    Widget stub(String label) => Scaffold(body: Text(label));
    router = GoRouter(
      initialLocation: AppRoutes.welcome,
      routes: [
        GoRoute(
          path: AppRoutes.welcome,
          builder: (context, state) => stub('welcome route'),
        ),
        GoRoute(
          path: AppRoutes.signIn,
          name: AppRoutes.signInName,
          builder: (context, state) => SignInScreen(
            handle: state.uri.queryParameters[AppRoutes.handleParam],
            verified: state.uri.queryParameters[AppRoutes.verifiedParam] == '1',
          ),
        ),
        GoRoute(
          path: AppRoutes.verifyEmail,
          name: AppRoutes.verifyEmailName,
          builder: (context, state) => const VerifyEmailScreen(),
        ),
        for (final (path, name) in [
          (AppRoutes.signUp, AppRoutes.signUpName),
          (AppRoutes.forgotPassword, AppRoutes.forgotPasswordName),
        ])
          GoRoute(
            path: path,
            name: name,
            builder: (context, state) => stub('$name route'),
          ),
      ],
    );
    addTearDown(router.dispose);
    await tester.pumpWidget(
      ProviderScope(
        overrides: [
          authRepositoryProvider.overrideWithValue(auth),
          sessionStoreProvider.overrideWithValue(store),
          if (session != null) sessionControllerProvider.overrideWith(session!),
        ],
        child: MaterialApp.router(
          theme: AppTheme.forLook(RelayLook.fresh),
          darkTheme: AppTheme.forLook(RelayLook.pop),
          themeMode: themeMode,
          localizationsDelegates: AppLocalizations.localizationsDelegates,
          supportedLocales: AppLocalizations.supportedLocales,
          builder: (context, child) => MediaQuery(
            data: MediaQuery.of(context).copyWith(textScaler: textScaler),
            child: child!,
          ),
          routerConfig: router,
        ),
      ),
    );
    await tester.pumpAndSettle();
    router.push(location);
    await tester.pumpAndSettle();
  }

  String get location => router.state.uri.toString();
}

/// A store whose saved-address read waits on [gate] while it is held, which is
/// the await that comes before a sign-in starts.
class _GatedUrlStore extends FakeSessionStore {
  _GatedUrlStore(this.gate) {
    serverUrl = 'http://192.168.1.20:8080';
  }

  Completer<void> gate;

  @override
  Future<String?> readServerUrl() async {
    await gate.future;
    return serverUrl;
  }
}

class _ThrowingWriteSessionStore extends FakeSessionStore {
  @override
  Future<void> writeSession(StoredSession value) async {
    throw StateError('keychain write failed');
  }
}

class _ThrowingUrlStore extends FakeSessionStore {
  bool throwOnRead = true;

  @override
  Future<String?> readServerUrl() async {
    if (throwOnRead) throw StateError('keychain read failed');
    return super.readServerUrl();
  }
}

class _SeededFailureSession extends SessionController {
  _SeededFailureSession(this.initialFailure);

  final RelayFailure initialFailure;

  @override
  SessionState build() => SessionState(
    status: SessionStatus.signedOut,
    failure: initialFailure,
    serverConfigured: true,
  );
}

class _SeededSession extends SessionController {
  _SeededSession(this.initialState);

  final SessionState initialState;

  @override
  SessionState build() => initialState;
}

Finder _username() => find.widgetWithText(TextField, 'Username');
Finder _password() => find.widgetWithText(TextField, 'Password');
Finder _signIn() => find.widgetWithText(FilledButton, 'Sign in');

Future<void> _fill(
  WidgetTester tester, {
  String handle = 'alice',
  String password = 'password123',
}) async {
  await tester.enterText(_username(), handle);
  await tester.enterText(_password(), password);
}

Future<void> _submit(WidgetTester tester) async {
  await tester.tap(_signIn());
  await tester.pumpAndSettle();
}

void main() {
  // Ported from login_screen_test "login shows the form with the default
  // server address": the address is now on the server chip.
  testWidgets('shows the form and the default server', (tester) async {
    await _App().pump(tester);

    expect(find.text('Welcome back'), findsOneWidget);
    expect(find.text('Sign in with your username.'), findsOneWidget);
    expect(_signIn(), findsOneWidget);
    expect(_username(), findsOneWidget);
    expect(_password(), findsOneWidget);
    expect(
      find.text(
        'Server: ${Uri.parse(SecureSessionStore.defaultServerUrl).host}:'
        '${Uri.parse(SecureSessionStore.defaultServerUrl).port}',
      ),
      findsOneWidget,
    );
  });

  // Ported from login_screen_test "login busy state shows a spinner".
  testWidgets('busy state shows a spinner on the button', (tester) async {
    final app = _App(auth: FakeAuthRepository()..loginGate = Completer());
    await app.pump(tester);
    await _fill(tester);

    await tester.tap(_signIn());
    await tester.pump();
    await tester.pump();

    expect(find.byType(CircularProgressIndicator), findsOneWidget);
    expect(tester.widget<TextField>(_username()).enabled, isFalse);

    app.auth.loginGate!.complete();
    await tester.pumpAndSettle();
  });

  // Regression (agy6 #9): drives the real SignInScreen while session.busy is
  // true and verifies tapping the ServerChip does not open ServerSheetForm.
  testWidgets('server chip does not open the sheet while login is busy', (
    tester,
  ) async {
    final app = _App(auth: FakeAuthRepository()..loginGate = Completer());
    await app.pump(tester);
    await _fill(tester);

    await tester.tap(_signIn());
    await tester.pump();
    await tester.pump();

    expect(app.auth.loginCalls, 1);
    await tester.ensureVisible(find.textContaining('Server: '));
    await tester.pump();
    await tester.tap(find.textContaining('Server: '));
    await tester.pump();
    expect(find.byType(ServerSheetForm), findsNothing);
    expect(find.widgetWithText(TextField, 'Server address'), findsNothing);

    app.auth.loginGate!.complete();
    await tester.pumpAndSettle();
  });

  // Regression: a second tap while the first sign-in is still checking the
  // server must not start a second login (cubic P2, sign_in_screen.dart:85).
  // The saved-address read is held, which is the await before login starts.
  testWidgets('a double tap starts one login', (tester) async {
    final gate = Completer<void>()..complete();
    final store = _GatedUrlStore(gate);
    final app = _App(auth: FakeAuthRepository(), store: store);
    await app.pump(tester);
    await _fill(tester);

    // Hold the saved-address read only for the taps, after the screen is up.
    store.gate = Completer<void>();
    await tester.tap(_signIn());
    await tester.tap(_signIn());
    await tester.pump();
    store.gate.complete();
    await tester.pumpAndSettle();

    expect(app.auth.loginCalls, 1);
  });

  // Regression (cubic sign_in_screen:176): ServerChip must stay disabled while
  // _submitting is awaiting savedServerUrl() before session.busy turns true.
  testWidgets('server chip is disabled while submitting before login starts', (
    tester,
  ) async {
    final gate = Completer<void>()..complete();
    final store = _GatedUrlStore(gate);
    final app = _App(auth: FakeAuthRepository(), store: store);
    await app.pump(tester);
    await _fill(tester);

    store.gate = Completer<void>();
    await tester.tap(_signIn());
    await tester.pump();

    expect(app.auth.loginCalls, 0);
    await tester.ensureVisible(find.text('Server: 192.168.1.20:8080'));
    await tester.pump();
    await tester.tap(find.text('Server: 192.168.1.20:8080'));
    await tester.pump();
    expect(find.widgetWithText(TextField, 'Server address'), findsNothing);

    store.gate.complete();
    await tester.pumpAndSettle();
    expect(app.auth.loginCalls, 1);
  });

  // Ported from login_screen_test "login invalid_credentials shows mapped
  // text"; the copy now says "username" (design/13 §5).
  testWidgets('invalid_credentials shows its banner', (tester) async {
    final app = _App(
      auth: FakeAuthRepository()
        ..failures['login'] = failure(RelayErrorCode.invalidCredentials),
    );
    await app.pump(tester);
    await _fill(tester, password: 'wrong-password');
    await _submit(tester);

    expect(find.text('Wrong username or password.'), findsOneWidget);
    expect(find.byType(RelayBanner), findsOneWidget);
  });

  // ADR-050: recovery is offered before any login and after every outcome,
  // so it says nothing about the account.
  for (final code in [
    null,
    RelayErrorCode.invalidCredentials,
    RelayErrorCode.emailNotVerified,
    RelayErrorCode.rateLimited,
    RelayErrorCode.internal,
  ]) {
    testWidgets('one Verify email entry is offered after ${code?.wire}', (
      tester,
    ) async {
      final app = _App(
        auth: FakeAuthRepository()
          ..failures.addAll({if (code != null) 'login': failure(code)}),
      );
      await app.pump(tester);
      if (code != null) {
        await _fill(tester);
        await _submit(tester);
        expect(
          tester.widget<RelayBanner>(find.byType(RelayBanner)).actionLabel,
          isNull,
        );
      }

      expect(find.text('Verify email'), findsOneWidget);
      expect(find.text('Enter email code'), findsNothing);
      expect(find.text('Send a new code'), findsNothing);

      await tester.ensureVisible(find.text('Verify email'));
      await tester.pumpAndSettle();
      await tester.tap(find.text('Verify email'));
      await tester.pumpAndSettle();
      expect(app.location, AppRoutes.verifyEmail);
      expect(app.router.canPop(), isTrue);
      // Entering a code and asking for one are both there at once.
      expect(find.byType(RelayCodeField), findsOneWidget);
      expect(find.text('Send me a code').hitTestable(), findsOneWidget);
    });
  }

  testWidgets('device_limit offers Reset password', (tester) async {
    final app = _App(
      auth: FakeAuthRepository()
        ..failures['login'] = failure(RelayErrorCode.deviceLimit),
    );
    await app.pump(tester);
    await _fill(tester);
    await _submit(tester);

    expect(
      find.text(
        "You're signed in on 5 devices, the most Relay allows. Remove one "
        'from another phone (You → Devices), or reset your password to sign '
        'out everywhere.',
      ),
      findsOneWidget,
    );
    await tester.ensureVisible(find.text('Reset password'));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Reset password'));
    await tester.pumpAndSettle();
    expect(app.location, AppRoutes.forgotPassword);

    app.router.pop();
    await tester.pumpAndSettle();
    await expectOnePage(
      tester,
      app.router,
      find.text('Reset password'),
      AppRoutes.forgotPassword,
    );
  });

  // Ported from unreachable_server_test "login names the typed address when
  // the server is unreachable": the address is now saved from the sheet.
  testWidgets('network names the saved address and offers Server', (
    tester,
  ) async {
    final app = _App(
      auth: FakeAuthRepository()
        ..failures['login'] = failure(RelayErrorCode.network),
    );
    await app.pump(tester);
    await tester.ensureVisible(find.textContaining('Server: '));
    await tester.pumpAndSettle();
    await tester.tap(find.textContaining('Server: '));
    await tester.pumpAndSettle();
    await tester.enterText(
      find.widgetWithText(TextField, 'Server address'),
      'http://192.168.1.20:8080',
    );
    await tester.tap(find.text('Save'));
    await tester.pumpAndSettle();

    await _fill(tester);
    await _submit(tester);

    expect(
      find.text(
        "Can't reach the server at http://192.168.1.20:8080. "
        "Check the address and that you're on the same Wi-Fi.",
      ),
      findsOneWidget,
    );
    expect(app.auth.lastServerUrl, 'http://192.168.1.20:8080');
    await tester.ensureVisible(find.widgetWithText(TextButton, 'Server'));
    await tester.pumpAndSettle();
    await tester.tap(find.widgetWithText(TextButton, 'Server'));
    await tester.pumpAndSettle();
    expect(find.widgetWithText(TextField, 'Server address'), findsOneWidget);
  });

  testWidgets('rate_limited shows its message and keeps the form usable', (
    tester,
  ) async {
    final app = _App(
      auth: FakeAuthRepository()
        ..failures['login'] = failure(RelayErrorCode.rateLimited),
    );
    await app.pump(tester);
    await _fill(tester);
    await _submit(tester);

    expect(
      find.text('Too many attempts. Wait a moment and try again.'),
      findsOneWidget,
    );
    expect(find.text('Sign out'), findsNothing);
    expect(app.store.session, isNull);
    expect(app.auth.loginCalls, 1);
    expect(tester.widget<TextField>(_username()).enabled, isTrue);
    expect(tester.widget<TextField>(_password()).enabled, isTrue);

    await _submit(tester);
    expect(app.auth.loginCalls, 2);
  });

  testWidgets('internal shows the generic text', (tester) async {
    final app = _App(
      auth: FakeAuthRepository()
        ..failures['login'] = failure(RelayErrorCode.internal),
    );
    await app.pump(tester);
    await _fill(tester);
    await _submit(tester);

    expect(
      find.text('Something went wrong on our side. Try again.'),
      findsOneWidget,
    );
  });

  // Regression (cubic P1, agy6 #1): a session persistence failure must not
  // report signedIn and must surface the generic error banner.
  testWidgets('storage write failure on login shows the generic error', (
    tester,
  ) async {
    final app = _App(store: _ThrowingWriteSessionStore());
    await app.pump(tester);
    await _fill(tester);
    await _submit(tester);

    expect(
      find.text('Something went wrong on our side. Try again.'),
      findsOneWidget,
    );
    expect(app.store.session, isNull);
  });

  // Regression (cubic sign_in_screen:104, agy6 #4): a read error from
  // savedServerUrl must show the generic failure instead of exposing a stale
  // session failure or appearing unresponsive.
  testWidgets(
    'savedServerUrl failure shows generic error and hides stale failure',
    (tester) async {
      final store = _ThrowingUrlStore()
        ..serverUrl = 'http://192.168.1.20:8080'
        ..throwOnRead = false;
      final app = _App(
        store: store,
        session: () => _SeededFailureSession(
          const RelayFailure(RelayErrorCode.unauthorized),
        ),
      );
      await app.pump(tester);
      await _fill(tester);

      // Fail only the submit-time read after ensureServer/initial chip load.
      store.throwOnRead = true;
      await _submit(tester);

      expect(find.text('Your session has ended. Sign in again.'), findsNothing);
      expect(
        find.text('Something went wrong on our side. Try again.'),
        findsOneWidget,
      );
      expect(app.auth.loginCalls, 0);
    },
  );

  // Regression (cubic sign_in_screen:104): an ensureServer read failure must
  // surface the generic failure rather than silently doing nothing.
  testWidgets('ensureServer storage read failure shows generic error', (
    tester,
  ) async {
    final app = _App(store: _ThrowingUrlStore()..throwOnRead = true);
    await app.pump(tester);
    await _fill(tester);
    await _submit(tester);

    expect(
      find.text('Something went wrong on our side. Try again.'),
      findsOneWidget,
    );
    expect(app.auth.loginCalls, 0);
  });

  // Ported from login_screen_test "login empty submit shows a validation
  // message".
  testWidgets('empty submit shows a validation message per field', (
    tester,
  ) async {
    final app = _App();
    await app.pump(tester);

    await _submit(tester);

    expect(find.text('This is required.'), findsNWidgets(2));
    expect(app.auth.loginCalls, 0);
  });

  testWidgets('the username is lower-cased and a pasted @ is dropped', (
    tester,
  ) async {
    await _App().pump(tester);

    await tester.enterText(_username(), '@Alice');

    expect(tester.widget<TextField>(_username()).controller?.text, 'alice');
  });

  // Ported from login_screen_test "login success stores the session".
  testWidgets('success stores the session', (tester) async {
    final app = _App();
    await app.pump(tester);
    await _fill(tester);
    await _submit(tester);

    expect(app.store.session?.userId, 'user-1');
    expect(app.auth.loginCalls, 1);
  });

  testWidgets('a verified handoff prefills the handle and shows the banner', (
    tester,
  ) async {
    final app = _App();
    await app.pump(tester, location: '/sign-in?handle=alice&verified=1');

    expect(tester.widget<TextField>(_username()).controller?.text, 'alice');
    expect(tester.widget<TextField>(_password()).controller?.text, isEmpty);
    expect(find.text('Email verified. Sign in to continue.'), findsOneWidget);
  });

  // ADR-051: Verify email knows no handle, so it passes none.
  testWidgets('a verified handoff without a handle names the new password', (
    tester,
  ) async {
    final app = _App();
    await app.pump(tester, location: '/sign-in?verified=1');

    expect(tester.widget<TextField>(_username()).controller?.text, isEmpty);
    expect(tester.widget<TextField>(_password()).controller?.text, isEmpty);
    expect(
      find.text('Email verified. Sign in with the password you just chose.'),
      findsOneWidget,
    );
    expect(app.auth.loginCalls, 0);
  });

  testWidgets('no verified banner without the flag', (tester) async {
    await _App().pump(tester);

    expect(find.textContaining('Email verified.'), findsNothing);
  });

  testWidgets('the links navigate by name', (tester) async {
    final app = _App();
    await app.pump(tester);

    await tester.tap(find.text('Forgot password?'));
    await tester.pumpAndSettle();
    expect(app.location, AppRoutes.forgotPassword);
    app.router.pop();
    await tester.pumpAndSettle();

    await tester.ensureVisible(find.text('Verify email'));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Verify email'));
    await tester.pumpAndSettle();
    expect(app.location, AppRoutes.verifyEmail);
    app.router.pop();
    await tester.pumpAndSettle();

    await tester.tap(find.text('New here? Create account'));
    await tester.pumpAndSettle();
    expect(app.location, AppRoutes.signUp);
    app.router.pop();
    await tester.pumpAndSettle();
    expect(app.location, AppRoutes.welcome);
  });

  testWidgets('the password field hides its text with a labelled toggle', (
    tester,
  ) async {
    await _App().pump(tester);

    expect(find.byTooltip('Show password'), findsOneWidget);
    final semantics = tester.ensureSemantics();
    expect(find.bySemanticsLabel(RegExp('Username')), findsWidgets);
    expect(find.bySemanticsLabel(RegExp('Password')), findsWidgets);
    semantics.dispose();
  });

  testWidgets('the keyboard does not correct the username', (tester) async {
    await _App().pump(tester);

    final editable = tester.widget<EditableText>(
      find.descendant(of: _username(), matching: find.byType(EditableText)),
    );
    expect(editable.autocorrect, isFalse);
  });

  testWidgets('sign in fits at 200% text in dark mode', (tester) async {
    tester.view.physicalSize = const Size(1080, 2400);
    tester.view.devicePixelRatio = 3;
    addTearDown(tester.view.reset);
    await _App().pump(
      tester,
      textScaler: doubleTextScaler,
      themeMode: ThemeMode.dark,
    );

    expect(tester.takeException(), isNull);
    expect(_signIn(), findsOneWidget);
  });

  testWidgets('shows non-blocking warning when credentialsNotCleared (F8)', (
    tester,
  ) async {
    final app = _App(
      session: () => _SeededSession(
        const SessionState(
          status: SessionStatus.signedOut,
          serverConfigured: true,
          credentialsNotCleared: true,
        ),
      ),
    );
    await app.pump(tester);

    expect(
      find.text('Your previous sign-in could not be cleared from this device.'),
      findsOneWidget,
    );
    final banner = tester.widget<RelayBanner>(
      find.widgetWithText(
        RelayBanner,
        'Your previous sign-in could not be cleared from this device.',
      ),
    );
    expect(banner.kind, RelayBannerKind.warning);
    expect(_signIn(), findsOneWidget);
  });

  testWidgets('no not-cleared warning when credentialsNotCleared is false', (
    tester,
  ) async {
    await _App().pump(tester);

    expect(
      find.text('Your previous sign-in could not be cleared from this device.'),
      findsNothing,
    );
  });
}
