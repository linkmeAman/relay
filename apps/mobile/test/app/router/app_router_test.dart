import 'dart:async';

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';
import 'package:relay/app/app.dart';
import 'package:relay/app/router/app_router.dart';
import 'package:relay/app/router/routes.dart';
import 'package:relay/app/screens/boot_screen.dart';
import 'package:relay/core/errors/relay_failure.dart';
import 'package:relay/core/ui/components/relay_avatar_button.dart';
import 'package:relay/core/ui/components/relay_banner.dart';
import 'package:relay/features/auth/application/session_controller.dart';
import 'package:relay/features/auth/application/session_state.dart';
import 'package:relay/features/auth/data/auth_repository.dart';
import 'package:relay/features/auth/presentation/screens/forgot_password_screen.dart';
import 'package:relay/features/auth/presentation/screens/reset_password_screen.dart';
import 'package:relay/features/auth/presentation/screens/restore_screen.dart';
import 'package:relay/features/auth/presentation/screens/sign_in_screen.dart';
import 'package:relay/features/auth/presentation/screens/sign_up_screen.dart';
import 'package:relay/features/auth/presentation/screens/update_required_screen.dart';
import 'package:relay/features/auth/presentation/screens/verify_email_screen.dart';
import 'package:relay/features/auth/presentation/screens/welcome_screen.dart';
import 'package:relay/features/chat/data/chat_repository.dart';
import 'package:relay/features/chat/presentation/screens/chats_screen.dart';
import 'package:relay/features/chat/presentation/screens/conversation_screen.dart';
import 'package:relay/features/chat/presentation/screens/new_chat_screen.dart';
import 'package:relay/features/devices/data/devices_repository.dart';
import 'package:relay/features/devices/presentation/screens/devices_screen.dart';
import 'package:relay/features/profile/data/profile_repository.dart';
import 'package:relay/features/profile/presentation/screens/you_screen.dart';
import 'package:relay/features/settings/data/settings_repository.dart';
import 'package:relay/features/settings/presentation/screens/licenses_screen.dart';
import 'package:relay/features/settings/presentation/screens/settings_screen.dart';
import 'package:relay/services/engine/engine_service.dart';
import 'package:relay/services/secure_storage/session_store.dart';

import '../../services/engine/engine_service_test.dart';
import '../../support/chat_fakes.dart';
import '../../support/fakes.dart';

const _signedOutRoutes = [
  AppRoutes.welcome,
  AppRoutes.signUp,
  AppRoutes.signIn,
  AppRoutes.verifyEmail,
  AppRoutes.forgotPassword,
  AppRoutes.resetPassword,
];

const _signedInRoutes = [
  AppRoutes.chats,
  AppRoutes.newChat,
  '/conversations/c-1',
  AppRoutes.you,
  AppRoutes.devices,
  AppRoutes.settings,
  AppRoutes.licenses,
];

String? _redirect(
  SessionStatus status,
  String location, {
  bool updateRequired = false,
}) => appRedirect(
  status: status,
  updateRequired: updateRequired,
  uri: Uri.parse(location),
);

/// The app under one container, so tests can drive and read the router.
class _App {
  _App({
    FakeAuthRepository? auth,
    FakeSessionStore? store,
    FakeChatRepository? chat,
    EngineService? engine,
  }) : auth = auth ?? FakeAuthRepository(),
       store = store ?? FakeSessionStore(),
       chat = chat ?? FakeChatRepository() {
    container = ProviderContainer(
      overrides: [
        authRepositoryProvider.overrideWithValue(this.auth),
        sessionStoreProvider.overrideWithValue(this.store),
        chatRepositoryProvider.overrideWithValue(this.chat),
        devicesRepositoryProvider.overrideWithValue(FakeDevicesRepository()),
        profileRepositoryProvider.overrideWithValue(FakeProfileRepository()),
        settingsRepositoryProvider.overrideWithValue(FakeSettingsRepository()),
        if (engine != null) engineServiceProvider.overrideWithValue(engine),
      ],
    );
  }

  final FakeAuthRepository auth;
  final FakeSessionStore store;
  final FakeChatRepository chat;
  late final ProviderContainer container;

  GoRouter get router => container.read(appRouterProvider);

  String get location => router.state.uri.toString();

  Future<void> pump(WidgetTester tester, {bool settle = true}) async {
    addTearDown(container.dispose);
    await tester.pumpWidget(
      UncontrolledProviderScope(container: container, child: const RelayApp()),
    );
    if (settle) await tester.pumpAndSettle();
  }
}

_App _signedIn() => _App(store: FakeSessionStore()..session = sampleSession());

void main() {
  group('redirect table (design/12 §3)', () {
    test('unknown always shows boot', () {
      expect(_redirect(SessionStatus.unknown, AppRoutes.boot), isNull);
      for (final location in [
        ..._signedOutRoutes,
        ..._signedInRoutes,
        AppRoutes.restore,
        AppRoutes.updateRequired,
      ]) {
        expect(
          _redirect(SessionStatus.unknown, location),
          AppRoutes.boot,
          reason: location,
        );
      }
    });

    test('signed out leaves boot, restore and signed-in routes for '
        'welcome', () {
      for (final location in [
        AppRoutes.boot,
        AppRoutes.restore,
        ..._signedInRoutes,
      ]) {
        expect(
          _redirect(SessionStatus.signedOut, location),
          AppRoutes.welcome,
          reason: location,
        );
      }
      expect(
        _redirect(SessionStatus.signedOut, '/chats?email=a@example.com'),
        AppRoutes.welcome,
      );
    });

    test('signed out stays on every signed-out route', () {
      for (final location in _signedOutRoutes) {
        expect(
          _redirect(SessionStatus.signedOut, location),
          isNull,
          reason: location,
        );
      }
    });

    test('signed out keeps ?email= only on the routes that use it', () {
      expect(
        _redirect(SessionStatus.signedOut, '/verify-email?email=a@example.com'),
        isNull,
      );
      expect(
        _redirect(
          SessionStatus.signedOut,
          '/reset-password?email=a@example.com',
        ),
        isNull,
      );
      expect(
        _redirect(SessionStatus.signedOut, '/sign-in?email=a@example.com'),
        AppRoutes.signIn,
      );
      expect(
        _redirect(SessionStatus.signedOut, '/welcome?email=a@example.com'),
        AppRoutes.welcome,
      );
      expect(
        _redirect(
          SessionStatus.signedOut,
          '/verify-email?email=a@example.com&next=x',
        ),
        '/verify-email?email=a%40example.com',
      );
    });

    test('signed in leaves boot, restore and signed-out routes for chats', () {
      for (final location in [
        AppRoutes.boot,
        AppRoutes.restore,
        ..._signedOutRoutes,
        '/verify-email?email=a@example.com',
        '/no-such-route',
        '/chats/typo',
        '/chats/new/extra',
        '/you/typo',
        '/you/settings/typo',
        '/conversations/',
        '/conversations/c-1/extra',
      ]) {
        expect(
          _redirect(SessionStatus.signedIn, location),
          AppRoutes.chats,
          reason: location,
        );
      }
    });

    test('signed in stays on every signed-in route', () {
      for (final location in _signedInRoutes) {
        expect(
          _redirect(SessionStatus.signedIn, location),
          isNull,
          reason: location,
        );
      }
    });

    test('restore failed always shows restore', () {
      expect(_redirect(SessionStatus.restoreFailed, AppRoutes.restore), isNull);
      for (final location in [
        AppRoutes.boot,
        ..._signedOutRoutes,
        ..._signedInRoutes,
      ]) {
        expect(
          _redirect(SessionStatus.restoreFailed, location),
          AppRoutes.restore,
          reason: location,
        );
      }
    });

    test('the update-required flag wins over every session status', () {
      for (final status in SessionStatus.values) {
        expect(
          _redirect(status, AppRoutes.updateRequired, updateRequired: true),
          isNull,
          reason: status.name,
        );
        for (final location in [
          AppRoutes.boot,
          AppRoutes.restore,
          ..._signedOutRoutes,
          ..._signedInRoutes,
        ]) {
          expect(
            _redirect(status, location, updateRequired: true),
            AppRoutes.updateRequired,
            reason: '${status.name} $location',
          );
        }
      }
    });
  });

  group('routes', () {
    testWidgets('every signed-out route resolves to its screen', (
      tester,
    ) async {
      final app = _App();
      await app.pump(tester);

      final screens = <String, Type>{
        AppRoutes.welcome: WelcomeScreen,
        AppRoutes.signUp: SignUpScreen,
        AppRoutes.signIn: SignInScreen,
        AppRoutes.verifyEmail: VerifyEmailScreen,
        AppRoutes.forgotPassword: ForgotPasswordScreen,
        AppRoutes.resetPassword: ResetPasswordScreen,
      };
      for (final entry in screens.entries) {
        app.router.go(entry.key);
        await tester.pumpAndSettle();
        expect(app.location, entry.key);
        expect(find.byType(entry.value), findsOneWidget, reason: entry.key);
      }
    });

    testWidgets('every signed-in route resolves to its screen', (tester) async {
      final app = _signedIn();
      await app.pump(tester);

      final screens = <String, Type>{
        AppRoutes.chats: ChatsScreen,
        AppRoutes.newChat: NewChatScreen,
        '/conversations/c-1': ConversationScreen,
        AppRoutes.you: YouScreen,
        AppRoutes.devices: DevicesScreen,
        AppRoutes.settings: SettingsScreen,
        AppRoutes.licenses: LicensesScreen,
      };
      for (final entry in screens.entries) {
        app.router.go(entry.key);
        await tester.pumpAndSettle();
        expect(app.location, entry.key);
        expect(find.byType(entry.value), findsOneWidget, reason: entry.key);
      }
    });

    testWidgets('the email routes pass ?email= to their screens', (
      tester,
    ) async {
      final app = _App();
      await app.pump(tester);

      // The focused code field's caret blinks without end, so pump past the
      // page transition instead of settling.
      app.router.go('/verify-email?email=a@example.com');
      await tester.pump();
      await tester.pump(const Duration(seconds: 1));
      expect(
        tester.widget<VerifyEmailScreen>(find.byType(VerifyEmailScreen)).email,
        'a@example.com',
      );

      app.router.go('/reset-password?email=b@example.com');
      await tester.pump();
      await tester.pump(const Duration(seconds: 1));
      expect(
        tester
            .widget<ResetPasswordScreen>(find.byType(ResetPasswordScreen))
            .email,
        'b@example.com',
      );
    });

    testWidgets('settings receives the session server read-only', (
      tester,
    ) async {
      final app = _signedIn();
      await app.pump(tester);

      app.router.go(AppRoutes.settings);
      await tester.pumpAndSettle();

      expect(
        tester.widget<SettingsScreen>(find.byType(SettingsScreen)).serverUrl,
        'http://127.0.0.1:8080',
      );
      expect(find.text('127.0.0.1:8080'), findsOneWidget);
    });
  });

  group('session flow', () {
    testWidgets('boot shows while the session restores, then leaves', (
      tester,
    ) async {
      final app = _signedIn();
      app.auth.restoreGate = Completer<void>();
      await app.pump(tester, settle: false);
      await tester.pump();

      expect(app.location, AppRoutes.boot);
      expect(find.byType(BootScreen), findsOneWidget);

      app.auth.restoreGate!.complete();
      await tester.pumpAndSettle();
      expect(app.location, AppRoutes.chats);
      expect(find.byType(BootScreen), findsNothing);
    });

    testWidgets('a restore that hangs leaves boot for restore after 10 s', (
      tester,
    ) async {
      final app = _signedIn();
      app.auth.restoreGate = Completer<void>();
      await app.pump(tester, settle: false);
      await tester.pump(const Duration(seconds: 9));
      expect(app.location, AppRoutes.boot);

      await tester.pump(const Duration(seconds: 1));
      await tester.pumpAndSettle();
      expect(app.location, AppRoutes.restore);
      expect(find.byType(RestoreScreen), findsOneWidget);
      expect(
        find.text(
          "Can't reach the server at http://127.0.0.1:8080. "
          "Check the address and that you're on the same Wi-Fi.",
        ),
        findsOneWidget,
      );

      app.auth.restoreGate!.complete();
      await tester.pumpAndSettle();
      expect(app.location, AppRoutes.restore);
    });

    testWidgets('signed-out user lands on welcome', (tester) async {
      final app = _App();
      await app.pump(tester);

      expect(app.location, AppRoutes.welcome);
      expect(find.byType(WelcomeScreen), findsOneWidget);
      expect(find.text('Devices'), findsNothing);
    });

    testWidgets(
      'restored session redirects to chats and sign out returns to welcome',
      (tester) async {
        final app = _signedIn();
        await app.pump(tester);
        expect(app.location, AppRoutes.chats);

        await tester.tap(find.byType(RelayAvatarButton));
        await tester.pumpAndSettle();
        expect(find.text('@alice'), findsOneWidget);

        await tester.tap(find.text('Settings'));
        await tester.pumpAndSettle();
        await tester.tap(find.text('Technical details'));
        await tester.pumpAndSettle();
        expect(find.text('user-1'), findsOneWidget);

        await tester.tap(find.byTooltip('Back'));
        await tester.pumpAndSettle();
        expect(app.location, AppRoutes.you);

        await tester.ensureVisible(find.text('Sign out'));
        await tester.pumpAndSettle();
        await tester.tap(find.text('Sign out'));
        await tester.pumpAndSettle();
        expect(find.text('Sign out of this device?'), findsOneWidget);
        await tester.tap(
          find.descendant(
            of: find.byType(AlertDialog),
            matching: find.widgetWithText(TextButton, 'Sign out'),
          ),
        );
        await tester.pumpAndSettle();

        expect(app.location, AppRoutes.welcome);
        expect(find.byType(WelcomeScreen), findsOneWidget);
        expect(app.store.session, isNull);
        expect(app.router.canPop(), isFalse);
      },
    );

    testWidgets(
      'transient restore error shows retry UI and recovers on retry',
      (tester) async {
        final auth = FakeAuthRepository()
          ..failures['restore'] = failure(RelayErrorCode.network);
        final app = _App(
          auth: auth,
          store: FakeSessionStore()..session = sampleSession(),
        );
        await app.pump(tester);

        expect(app.location, AppRoutes.restore);
        expect(
          find.text(
            "Can't reach the server at http://127.0.0.1:8080. "
            "Check the address and that you're on the same Wi-Fi.",
          ),
          findsOneWidget,
        );
        expect(find.widgetWithText(FilledButton, 'Try again'), findsOneWidget);
        expect(app.store.session, isNotNull);

        auth.failures.remove('restore');
        await tester.tap(find.widgetWithText(FilledButton, 'Try again'));
        await tester.pumpAndSettle();

        expect(app.location, AppRoutes.chats);
        await tester.tap(find.byType(RelayAvatarButton));
        await tester.pumpAndSettle();
        expect(find.text('@alice'), findsOneWidget);
      },
    );

    testWidgets(
      'an offline restore the engine kept opens local chats, not restore',
      (tester) async {
        final stored = sampleSession();
        final auth = FakeAuthRepository()
          ..failures['restore'] = failure(RelayErrorCode.network)
          ..engineIdentity = SessionIdentity(
            userId: stored.userId,
            deviceId: stored.deviceId,
            sessionId: stored.sessionId,
          );
        final app = _App(
          auth: auth,
          store: FakeSessionStore()..session = stored,
        );
        await app.pump(tester);

        expect(app.location, AppRoutes.chats);
        expect(app.store.session, stored);
      },
    );

    testWidgets('sign-in replaces the stack with chats', (tester) async {
      final app = _App();
      await app.pump(tester);

      await tester.tap(find.text('I already have an account'));
      await tester.pumpAndSettle();
      expect(app.location, AppRoutes.signIn);
      expect(app.router.canPop(), isTrue);

      await tester.enterText(
        find.widgetWithText(TextField, 'Username'),
        'alice',
      );
      await tester.enterText(
        find.widgetWithText(TextField, 'Password'),
        'password123',
      );
      await tester.tap(find.widgetWithText(FilledButton, 'Sign in'));
      await tester.pumpAndSettle();

      expect(app.location, AppRoutes.chats);
      expect(app.router.canPop(), isFalse);
      expect(find.byType(WelcomeScreen), findsNothing);
      expect(find.byType(SignInScreen), findsNothing);
    });

    testWidgets('a remote sign-out returns to welcome with the reason', (
      tester,
    ) async {
      final bridge = FakeEngineBridge();
      final store = FakeSessionStore()..session = sampleSession();
      final engine = EngineService(
        bridge: bridge,
        sessionStore: store,
        platform: 'android',
      );
      addTearDown(engine.dispose);
      await engine.ensureStarted();
      final app = _App(store: store, engine: engine);
      await app.pump(tester);
      expect(app.location, AppRoutes.chats);

      bridge.emit(EngineSessionEvent.rotated(sampleSession()));
      await tester.pump();
      bridge.emit(const EngineSessionEvent.signedOut());
      await tester.pumpAndSettle();

      expect(app.location, AppRoutes.welcome);
      expect(
        find.text(
          'This device was signed out. Sign in again to keep chatting.',
        ),
        findsOneWidget,
      );
    });

    testWidgets('the engine asking for an update blocks every route', (
      tester,
    ) async {
      final app = _signedIn();
      await app.pump(tester);
      expect(app.location, AppRoutes.chats);

      app.chat.setPhase(ConnectionPhase.updateRequired);
      await tester.pumpAndSettle();
      expect(app.location, AppRoutes.updateRequired);
      expect(find.byType(UpdateRequiredScreen), findsOneWidget);

      app.router.go(AppRoutes.you);
      await tester.pumpAndSettle();
      expect(app.location, AppRoutes.updateRequired);
    });

    // ADR-040: close 4012 keeps the session, so the app stays signed in on
    // chats and only the banner offers a reconnect.
    testWidgets('a replaced connection neither signs out nor blocks', (
      tester,
    ) async {
      final app = _signedIn();
      await app.pump(tester);
      expect(app.location, AppRoutes.chats);

      app.chat.setPhase(ConnectionPhase.replaced);
      await tester.pumpAndSettle(const Duration(seconds: 3));
      expect(app.location, AppRoutes.chats);
      expect(find.byType(ChatsScreen), findsOneWidget);
      expect(find.byType(UpdateRequiredScreen), findsNothing);
      await tester.tap(
        find.text('This device connected elsewhere. Tap to reconnect.'),
      );
      await tester.pumpAndSettle();
      expect(app.chat.reconnectCalls, 1);
      expect(app.location, AppRoutes.chats);
    });

    // ADR-042, UID-023: after three rejected connections with refreshed
    // credentials the app stays signed in on chats, shows no modal, and only
    // the banner offers a retry.
    testWidgets('a failed connection neither signs out nor shows a modal', (
      tester,
    ) async {
      final app = _signedIn();
      await app.pump(tester);
      expect(app.location, AppRoutes.chats);

      app.chat.setPhase(ConnectionPhase.connectionFailed);
      await tester.pumpAndSettle(const Duration(seconds: 3));
      expect(app.location, AppRoutes.chats);
      expect(find.byType(ChatsScreen), findsOneWidget);
      expect(find.byType(UpdateRequiredScreen), findsNothing);
      expect(find.byType(Dialog), findsNothing);
      expect(find.byType(AlertDialog), findsNothing);
      await tester.tap(find.text("Can't connect – Retry"));
      await tester.pumpAndSettle();
      expect(app.chat.reconnectCalls, 1);
      expect(app.location, AppRoutes.chats);
    });
  });

  group('back behaviour (design/12 §4)', () {
    testWidgets('back from a cold-opened chat goes to chats', (tester) async {
      final app = _signedIn();
      await app.pump(tester);

      app.router.go('/conversations/c-1');
      await tester.pumpAndSettle();
      expect(app.router.canPop(), isFalse);

      await tester.tap(find.byTooltip('Back'));
      await tester.pumpAndSettle();
      expect(app.location, AppRoutes.chats);

      app.router.go('/conversations/c-1');
      await tester.pumpAndSettle();
      await tester.binding.handlePopRoute();
      await tester.pumpAndSettle();
      expect(app.location, AppRoutes.chats);
    });

    testWidgets('new chat is replaced by the chat it opens', (tester) async {
      final app = _signedIn();
      await app.pump(tester);

      await tester.tap(find.text('New chat'));
      await tester.pumpAndSettle();
      expect(app.location, AppRoutes.newChat);

      await tester.enterText(find.byType(TextField), 'alice');
      await tester.pump(const Duration(milliseconds: 400));
      await tester.pumpAndSettle();
      await tester.tap(find.text('Tap to start chatting'));
      await tester.pumpAndSettle();
      expect(app.location, '/conversations/c-1');

      await tester.tap(find.byTooltip('Back'));
      await tester.pumpAndSettle();
      expect(app.location, AppRoutes.chats);
      expect(find.byType(NewChatScreen), findsNothing);
    });

    testWidgets('chats → you → devices and back again', (tester) async {
      final app = _signedIn();
      await app.pump(tester);

      await tester.tap(find.byType(RelayAvatarButton));
      await tester.pumpAndSettle();
      await tester.tap(find.text('Devices'));
      await tester.pumpAndSettle();
      expect(app.location, AppRoutes.devices);

      await tester.tap(find.byTooltip('Back'));
      await tester.pumpAndSettle();
      expect(app.location, AppRoutes.you);
      await tester.tap(find.byTooltip('Back'));
      await tester.pumpAndSettle();
      expect(app.location, AppRoutes.chats);
    });
  });

  testWidgets('app lifecycle pause and resume notify engine service', (
    tester,
  ) async {
    final bridge = FakeEngineBridge();
    final store = FakeSessionStore();
    final engine = EngineService(
      bridge: bridge,
      sessionStore: store,
      platform: 'android',
    );
    addTearDown(engine.dispose);
    await engine.ensureStarted();

    await _App(store: store, engine: engine).pump(tester);

    tester.binding.handleAppLifecycleStateChanged(AppLifecycleState.resumed);
    tester.binding.handleAppLifecycleStateChanged(AppLifecycleState.inactive);
    tester.binding.handleAppLifecycleStateChanged(AppLifecycleState.hidden);
    tester.binding.handleAppLifecycleStateChanged(AppLifecycleState.paused);
    tester.binding.handleAppLifecycleStateChanged(AppLifecycleState.hidden);
    tester.binding.handleAppLifecycleStateChanged(AppLifecycleState.inactive);
    tester.binding.handleAppLifecycleStateChanged(AppLifecycleState.resumed);

    expect(bridge.calls, containsAllInOrder(['pause', 'resume']));
  });

  group('D1: lifecycle around sign-out and sign-in (UIA-037, CE-047)', () {
    late FakeEngineBridge bridge;
    late FakeSessionStore store;
    late EngineService engine;
    late _App app;

    Future<void> setUpApp(WidgetTester tester) async {
      bridge = FakeEngineBridge();
      store = FakeSessionStore();
      engine = EngineService(
        bridge: bridge,
        sessionStore: store,
        platform: 'android',
      );
      addTearDown(engine.dispose);
      await engine.ensureStarted();
      app = _App(store: store, engine: engine);
      await app.pump(tester);
      tester.binding.handleAppLifecycleStateChanged(AppLifecycleState.resumed);
      expect(app.location, AppRoutes.welcome);
    }

    void background(WidgetTester tester) {
      tester.binding.handleAppLifecycleStateChanged(AppLifecycleState.inactive);
      tester.binding.handleAppLifecycleStateChanged(AppLifecycleState.hidden);
      tester.binding.handleAppLifecycleStateChanged(AppLifecycleState.paused);
    }

    void foreground(WidgetTester tester) {
      tester.binding.handleAppLifecycleStateChanged(AppLifecycleState.hidden);
      tester.binding.handleAppLifecycleStateChanged(AppLifecycleState.inactive);
      tester.binding.handleAppLifecycleStateChanged(AppLifecycleState.resumed);
    }

    Future<void> signIn(WidgetTester tester) async {
      final ok = await app.container
          .read(sessionControllerProvider.notifier)
          .login(
            serverUrl: 'http://127.0.0.1:8080',
            handle: 'alice',
            password: 'password123',
          );
      expect(ok, isTrue);
      await tester.pumpAndSettle();
      expect(app.location, AppRoutes.chats);
    }

    List<String> lifecycleCalls() => bridge.calls
        .where((call) => call == 'pause' || call == 'resume')
        .toList();

    testWidgets('a pause while signed out is resumed in the foreground', (
      tester,
    ) async {
      await setUpApp(tester);
      background(tester);
      foreground(tester);
      expect(lifecycleCalls(), ['pause', 'resume']);
      await signIn(tester);
      // Nothing was held, so signing in sends no further lifecycle call.
      expect(lifecycleCalls(), ['pause', 'resume']);
    });

    testWidgets('a sign-in in the foreground resumes a pause still held', (
      tester,
    ) async {
      await setUpApp(tester);
      // The engine still holds a pause although the app is in the foreground,
      // as when a resume never reached it.
      engine.pause();
      expect(lifecycleCalls(), ['pause']);
      await signIn(tester);
      expect(lifecycleCalls(), ['pause', 'resume']);
    });

    testWidgets('a sign-in in the background keeps the pause', (tester) async {
      await setUpApp(tester);
      background(tester);
      await signIn(tester);
      expect(lifecycleCalls(), ['pause']);
      foreground(tester);
      expect(lifecycleCalls(), ['pause', 'resume']);
    });
  });

  group('credential persistence warnings (F8)', () {
    testWidgets(
      'shows non-blocking warning on chats when rotated write fails and clears '
      'once storage succeeds',
      (tester) async {
        final bridge = FakeEngineBridge();
        final store = _FailingSessionStore()..session = sampleSession();
        final engine = EngineService(
          bridge: bridge,
          sessionStore: store,
          platform: 'android',
          retryDelay: (_) async {},
        );
        addTearDown(engine.dispose);
        await engine.ensureStarted();

        final app = _App(store: store, engine: engine);
        await app.pump(tester);
        expect(app.location, AppRoutes.chats);

        store.failWrite = true;
        bridge.emit(
          EngineSessionEvent.rotated(
            sampleSession(refreshToken: 'rotated-unsaved'),
          ),
        );
        await engine.flushEvents();
        await tester.pumpAndSettle();

        const warning =
            'Your sign-in could not be saved on this device; '
            'you may need to sign in again next time.';
        expect(app.location, AppRoutes.chats);
        expect(find.text(warning), findsOneWidget);

        for (final route in _signedInRoutes) {
          app.router.go(route);
          await tester.pumpAndSettle();
          expect(find.text(warning), findsOneWidget, reason: route);
        }

        store.failWrite = false;
        bridge.emit(
          EngineSessionEvent.rotated(
            sampleSession(refreshToken: 'rotated-saved'),
          ),
        );
        await engine.flushEvents();
        await tester.pumpAndSettle();

        expect(find.text(warning), findsNothing);
      },
    );

    testWidgets(
      'shows non-blocking warning on welcome and sign-in when sign-out clear '
      'fails',
      (tester) async {
        final bridge = FakeEngineBridge();
        final store = _FailingSessionStore()..session = sampleSession();
        final engine = EngineService(
          bridge: bridge,
          sessionStore: store,
          platform: 'android',
          retryDelay: (_) async {},
        );
        addTearDown(engine.dispose);
        await engine.ensureStarted();

        final app = _App(store: store, engine: engine);
        await app.pump(tester);
        expect(app.location, AppRoutes.chats);

        bridge.emit(EngineSessionEvent.rotated(sampleSession()));
        await engine.flushEvents();
        await tester.pump();

        store.failClear = true;
        bridge.emit(const EngineSessionEvent.signedOut());
        await engine.flushEvents();
        await tester.pumpAndSettle();

        const warning =
            'Your previous sign-in could not be cleared from this device.';
        expect(app.location, AppRoutes.welcome);
        expect(find.text(warning), findsOneWidget);

        await tester.tap(find.text('I already have an account'));
        await tester.pumpAndSettle();
        expect(app.location, AppRoutes.signIn);
        expect(find.text(warning), findsOneWidget);
      },
    );

    testWidgets(
      'places credentials warning below app bar with one status inset, '
      'survives 200% text scale, toggles in place, and navigates back on all '
      'five secondary routes',
      (tester) async {
        final dpr = tester.view.devicePixelRatio;
        tester.view.padding = FakeViewPadding(top: 44 * dpr);
        tester.view.viewPadding = FakeViewPadding(top: 44 * dpr);
        tester.platformDispatcher.textScaleFactorTestValue = 2.0;
        addTearDown(tester.view.resetPadding);
        addTearDown(tester.view.resetViewPadding);
        addTearDown(tester.platformDispatcher.clearTextScaleFactorTestValue);

        final bridge = FakeEngineBridge();
        final store = _FailingSessionStore()..session = sampleSession();
        final engine = EngineService(
          bridge: bridge,
          sessionStore: store,
          platform: 'android',
          retryDelay: (_) async {},
        );
        addTearDown(engine.dispose);
        await engine.ensureStarted();

        final app = _App(store: store, engine: engine);
        await app.pump(tester);
        expect(app.location, AppRoutes.chats);

        store.failWrite = true;
        bridge.emit(
          EngineSessionEvent.rotated(
            sampleSession(refreshToken: 'rotated-unsaved'),
          ),
        );
        await engine.flushEvents();
        await tester.pumpAndSettle();

        const warning =
            'Your sign-in could not be saved on this device; '
            'you may need to sign in again next time.';

        Future<void> verifyRoute({
          required String route,
          required Type screenType,
          required String backRoute,
          required Future<void> Function() open,
        }) async {
          await open();
          expect(app.location, route);
          expect(find.byType(screenType), findsOneWidget);

          final appBarRect = tester.getRect(find.byType(AppBar));
          final bannerRect = tester.getRect(
            find.ancestor(
              of: find.text(warning),
              matching: find.byType(RelayBanner),
            ),
          );
          expect(appBarRect.top, 0, reason: '$route app bar owns top edge');
          expect(
            bannerRect.top,
            greaterThanOrEqualTo(appBarRect.bottom),
            reason: '$route warning sits below app bar',
          );
          expect(
            bannerRect.top - appBarRect.bottom,
            lessThan(44.0),
            reason: '$route must not add a second top status inset',
          );
          expect(tester.takeException(), isNull, reason: '$route 200% scale');

          // Toggling the notifier removes and restores the warning in place
          // without replacing the route or screen element.
          final beforeElement = tester.element(find.byType(screenType));
          store.failWrite = false;
          bridge.emit(
            EngineSessionEvent.rotated(
              sampleSession(refreshToken: 'rotated-saved'),
            ),
          );
          await engine.flushEvents();
          await tester.pumpAndSettle();
          expect(app.location, route);
          expect(find.text(warning), findsNothing);
          expect(
            identical(tester.element(find.byType(screenType)), beforeElement),
            isTrue,
            reason: '$route must update without route replacement',
          );

          store.failWrite = true;
          bridge.emit(
            EngineSessionEvent.rotated(
              sampleSession(refreshToken: 'rotated-unsaved-again'),
            ),
          );
          await engine.flushEvents();
          await tester.pumpAndSettle();
          expect(app.location, route);
          expect(find.text(warning), findsOneWidget);
          expect(
            identical(tester.element(find.byType(screenType)), beforeElement),
            isTrue,
            reason: '$route must restore without route replacement',
          );
          expect(tester.takeException(), isNull, reason: '$route restore');

          await tester.tap(find.byTooltip('Back'));
          await tester.pumpAndSettle();
          expect(app.location, backRoute);
        }

        // 1. New chat (from Chats).
        await verifyRoute(
          route: AppRoutes.newChat,
          screenType: NewChatScreen,
          backRoute: AppRoutes.chats,
          open: () async {
            await tester.tap(find.text('New chat'));
            await tester.pumpAndSettle();
          },
        );

        // 2. You (from Chats).
        await verifyRoute(
          route: AppRoutes.you,
          screenType: YouScreen,
          backRoute: AppRoutes.chats,
          open: () async {
            await tester.tap(find.byType(RelayAvatarButton));
            await tester.pumpAndSettle();
          },
        );

        // 3. Devices (from You).
        await tester.tap(find.byType(RelayAvatarButton));
        await tester.pumpAndSettle();
        await verifyRoute(
          route: AppRoutes.devices,
          screenType: DevicesScreen,
          backRoute: AppRoutes.you,
          open: () async {
            await tester.ensureVisible(find.text('Devices'));
            await tester.pumpAndSettle();
            await tester.tap(find.text('Devices'));
            await tester.pumpAndSettle();
          },
        );

        // 4. Settings (from You).
        await verifyRoute(
          route: AppRoutes.settings,
          screenType: SettingsScreen,
          backRoute: AppRoutes.you,
          open: () async {
            await tester.ensureVisible(find.text('Settings'));
            await tester.pumpAndSettle();
            await tester.tap(find.text('Settings'));
            await tester.pumpAndSettle();
          },
        );

        // 5. Licenses (from Settings).
        await tester.ensureVisible(find.text('Settings'));
        await tester.pumpAndSettle();
        await tester.tap(find.text('Settings'));
        await tester.pumpAndSettle();
        await verifyRoute(
          route: AppRoutes.licenses,
          screenType: LicensesScreen,
          backRoute: AppRoutes.settings,
          open: () async {
            await tester.ensureVisible(find.text('Open-source licenses'));
            await tester.pumpAndSettle();
            await tester.tap(find.text('Open-source licenses'));
            await tester.pumpAndSettle();
          },
        );
      },
    );
  });
}

class _FailingSessionStore extends FakeSessionStore {
  bool failWrite = false;
  bool failClear = false;

  @override
  Future<void> writeSession(StoredSession value) async {
    if (failWrite) throw StateError('keychain write failed');
    await super.writeSession(value);
  }

  @override
  Future<void> clearSession() async {
    if (failClear) throw StateError('keychain delete failed');
    await super.clearSession();
  }
}
