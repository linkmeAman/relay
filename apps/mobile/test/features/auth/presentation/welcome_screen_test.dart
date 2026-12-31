import 'dart:async';

import 'package:relay/core/ui/theme/relay_look.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';
import 'package:relay/app/router/routes.dart';
import 'package:relay/core/errors/relay_failure.dart';
import 'package:relay/core/l10n/app_localizations.dart';
import 'package:relay/core/ui/brand/relay_illustration.dart';
import 'package:relay/core/ui/brand/relay_mark.dart';
import 'package:relay/core/ui/brand/relay_wordmark.dart';
import 'package:relay/core/ui/theme/app_theme.dart';
import 'package:relay/features/auth/application/session_controller.dart';
import 'package:relay/features/auth/application/session_state.dart';
import 'package:relay/features/auth/data/auth_repository.dart';
import 'package:relay/features/auth/presentation/screens/welcome_screen.dart';
import 'package:relay/services/secure_storage/session_store.dart';

import '../../../support/fakes.dart';
import '../../../support/pump.dart';

class _SignedOutSession extends SessionController {
  _SignedOutSession(this.initial);

  final SessionState initial;

  @override
  SessionState build() => initial;
}

/// Its server address is read only when [gate] completes.
class _SlowStore extends FakeSessionStore {
  final gate = Completer<void>();

  @override
  Future<String?> readServerUrl() async {
    await gate.future;
    return super.readServerUrl();
  }
}

Future<GoRouter> _pump(
  WidgetTester tester, {
  SessionState state = const SessionState(
    status: SessionStatus.signedOut,
    serverConfigured: true,
  ),
  String? serverUrl = 'http://192.168.1.46:8080',
  FakeSessionStore? store,
  bool releaseMode = false,
  bool disableAnimations = false,
  ThemeMode themeMode = ThemeMode.light,
}) async {
  final router = GoRouter(
    initialLocation: AppRoutes.welcome,
    routes: [
      GoRoute(
        path: AppRoutes.welcome,
        name: AppRoutes.welcomeName,
        builder: (context, state) => WelcomeScreen(releaseMode: releaseMode),
      ),
      GoRoute(
        path: AppRoutes.signUp,
        name: AppRoutes.signUpName,
        builder: (context, state) => const Text('sign-up route'),
      ),
      GoRoute(
        path: AppRoutes.signIn,
        name: AppRoutes.signInName,
        builder: (context, state) => const Text('sign-in route'),
      ),
    ],
  );
  addTearDown(router.dispose);
  await tester.pumpWidget(
    ProviderScope(
      overrides: [
        sessionControllerProvider.overrideWith(() => _SignedOutSession(state)),
        authRepositoryProvider.overrideWithValue(FakeAuthRepository()),
        sessionStoreProvider.overrideWithValue(
          (store ?? FakeSessionStore())..serverUrl = serverUrl,
        ),
      ],
      child: MaterialApp.router(
        theme: AppTheme.forLook(RelayLook.fresh),
        darkTheme: AppTheme.forLook(RelayLook.pop),
        themeMode: themeMode,
        localizationsDelegates: AppLocalizations.localizationsDelegates,
        supportedLocales: AppLocalizations.supportedLocales,
        builder: (context, child) => MediaQuery(
          data: MediaQuery.of(context)
              .copyWith(disableAnimations: disableAnimations),
          child: child!,
        ),
        routerConfig: router,
      ),
    ),
  );
  // The chip keeps turning until the address is read.
  store == null ? await tester.pumpAndSettle() : await tester.pump();
  return router;
}

void main() {
  testWidgets('welcome shows its title and both ways in', (tester) async {
    await _pump(tester);

    expect(find.text('Pass it on.'), findsOneWidget);
    expect(find.text('Private one-to-one chats.'), findsOneWidget);
    expect(find.text('Create account'), findsOneWidget);
    expect(find.text('I already have an account'), findsOneWidget);
    expect(find.text('Server: 192.168.1.46:8080'), findsOneWidget);
  });

  testWidgets('create account opens sign-up over welcome', (tester) async {
    final router = await _pump(tester);

    await tester.tap(find.text('Create account'));
    await tester.pumpAndSettle();

    expect(router.state.uri.path, AppRoutes.signUp);
    expect(router.canPop(), isTrue);
  });

  testWidgets('I already have an account opens sign-in over welcome', (
    tester,
  ) async {
    final router = await _pump(tester);

    await tester.tap(find.text('I already have an account'));
    await tester.pumpAndSettle();

    expect(router.state.uri.path, AppRoutes.signIn);
    expect(router.canPop(), isTrue);
  });

  testWidgets('a state with no confirmed server asks for one', (tester) async {
    // The default state is not configured: the engine must confirm a server
    // before the chip shows the saved address (UIA-019).
    await _pump(
      tester,
      state: const SessionState(status: SessionStatus.signedOut),
    );

    expect(find.text('Set server'), findsOneWidget);
    expect(find.text('Server: 192.168.1.46:8080'), findsNothing);
  });

  testWidgets('the server chip opens the Server sheet', (tester) async {
    await _pump(tester);

    await tester.tap(find.text('Server: 192.168.1.46:8080'));
    await tester.pumpAndSettle();

    expect(find.widgetWithText(TextField, 'Server address'), findsOneWidget);
  });

  testWidgets('a missing server forces the sheet before navigating', (
    tester,
  ) async {
    final router = await _pump(tester, releaseMode: true);
    expect(find.text('Set server'), findsOneWidget);

    await tester.tap(find.text('Create account'));
    await tester.pumpAndSettle();
    expect(router.state.uri.path, AppRoutes.welcome);
    expect(find.widgetWithText(TextField, 'Server address'), findsOneWidget);

    await tester.enterText(
      find.widgetWithText(TextField, 'Server address'),
      'https://relay.example.com',
    );
    await tester.tap(find.text('Save'));
    await tester.pumpAndSettle();

    expect(router.state.uri.path, AppRoutes.signUp);
  });

  testWidgets('two taps while the address is read ask for a server once', (
    tester,
  ) async {
    final store = _SlowStore();
    final router = await _pump(tester, releaseMode: true, store: store);
    await tester.tap(find.text('Create account'));
    await tester.tap(find.text('Create account'));
    store.gate.complete();
    await tester.pumpAndSettle();
    final address = find.widgetWithText(TextField, 'Server address');
    expect(address, findsOneWidget);

    await tester.enterText(address, 'https://relay.example.com');
    await tester.tap(find.text('Save'));
    await tester.pumpAndSettle();
    expect(router.state.uri.path, AppRoutes.signUp);
    router.pop();
    await tester.pumpAndSettle();
    expect(router.state.uri.path, AppRoutes.welcome);
    expect(router.canPop(), isFalse);
  });

  testWidgets('closing the sheet without saving stays on welcome', (
    tester,
  ) async {
    final router = await _pump(tester, serverUrl: '');

    await tester.tap(find.text('I already have an account'));
    await tester.pumpAndSettle();
    await tester.tapAt(const Offset(10, 10));
    await tester.pumpAndSettle();

    expect(router.state.uri.path, AppRoutes.welcome);
  });

  // Ported from the old welcome test "a remote sign-out shows the session
  // failure": the copy is now the UID-021 banner (design/13 §2).
  testWidgets('a remote sign-out shows the signed-out banner', (tester) async {
    await _pump(
      tester,
      state: const SessionState(
        status: SessionStatus.signedOut,
        failure: RelayFailure(RelayErrorCode.unauthorized),
      ),
    );

    expect(
      find.text('This device was signed out. Sign in again to keep chatting.'),
      findsOneWidget,
    );
  });

  testWidgets('no banner without a remote sign-out', (tester) async {
    await _pump(
      tester,
      state: const SessionState(
        status: SessionStatus.signedOut,
        failure: RelayFailure(RelayErrorCode.invalidCredentials),
      ),
    );

    expect(find.textContaining('This device was signed out'), findsNothing);
  });

  testWidgets('the mark draws in, and is static under reduced motion', (
    tester,
  ) async {
    await _pump(tester, disableAnimations: true);
    await tester.pump();
    expect(tester.hasRunningAnimations, isFalse);
    expect(
      tester.widget<RelayMark>(find.byType(RelayMark).first).animate,
      isTrue,
    );
  });

  testWidgets('the drawing, the logo and the words stand centred between '
      'equal spaces', (tester) async {
    tester.view
      ..devicePixelRatio = 1
      ..physicalSize = const Size(392, 800);
    addTearDown(tester.view.reset);
    await _pump(tester);

    final drawing = tester.getRect(find.byType(RelayIllustration));
    final words = tester.getRect(find.text('Private one-to-one chats.'));
    final word = find.descendant(
      of: find.byType(RelayWordmark),
      matching: find.byType(Text),
    );
    final logo = tester
        .getRect(find.byType(RelayMark))
        .expandToInclude(tester.getRect(word));
    for (final rect in [drawing, logo, words]) {
      expect(rect.center.dx, moreOrLessEquals(196, epsilon: 1));
    }
    final page = tester.getRect(
      find.ancestor(
        of: find.byType(RelayIllustration),
        matching: find.byType(SingleChildScrollView),
      ),
    );
    expect(
      drawing.top - page.top,
      moreOrLessEquals(page.bottom - words.bottom, epsilon: 1),
    );
  });

  testWidgets('welcome works in dark mode', (tester) async {
    await _pump(tester, themeMode: ThemeMode.dark);

    expect(tester.takeException(), isNull);
    expect(find.text('Pass it on.'), findsOneWidget);
  });

  testWidgets('welcome fits at 200% text', (tester) async {
    await tester.pumpWidget(
      relayTestApp(
        const WelcomeScreen(),
        overrides: [
          authRepositoryProvider.overrideWithValue(FakeAuthRepository()),
          sessionStoreProvider.overrideWithValue(FakeSessionStore()),
        ],
        textScaler: doubleTextScaler,
      ),
    );
    await tester.pumpAndSettle();

    expect(tester.takeException(), isNull);
  });

  testWidgets('shows warning banner when credentialsNotCleared is true (F8)', (
    tester,
  ) async {
    await _pump(
      tester,
      state: const SessionState(
        status: SessionStatus.signedOut,
        serverConfigured: true,
        credentialsNotCleared: true,
      ),
    );

    expect(
      find.text('Your previous sign-in could not be cleared from this device.'),
      findsOneWidget,
    );
    expect(find.text('I already have an account'), findsOneWidget);
  });
}
