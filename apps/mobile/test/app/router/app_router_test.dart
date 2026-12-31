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
import 'package:relay/features/chat/data/saved_messages_repository.dart';
import 'package:relay/features/chat/data/contacts_repository.dart';
import 'package:relay/features/chat/presentation/screens/blocked_people_screen.dart';
import 'package:relay/features/chat/presentation/screens/chat_info_screen.dart';
import 'package:relay/features/chat/presentation/screens/chats_screen.dart';
import 'package:relay/features/chat/presentation/screens/conversation_screen.dart';
import 'package:relay/features/chat/presentation/screens/new_chat_screen.dart';
import 'package:relay/features/chat/presentation/screens/report_sent_screen.dart';
import 'package:relay/features/devices/data/devices_repository.dart';
import 'package:relay/features/devices/presentation/screens/devices_screen.dart';
import 'package:relay/features/profile/data/profile_repository.dart';
import 'package:relay/features/profile/presentation/screens/you_screen.dart';
import 'package:relay/features/reminders/presentation/screens/reminders_screen.dart';
import 'package:relay/features/settings/data/settings_repository.dart';
import 'package:relay/features/settings/presentation/screens/delete_account_screen.dart';
import 'package:relay/features/settings/presentation/screens/licenses_screen.dart';
import 'package:relay/features/settings/presentation/screens/settings_screen.dart';
import 'package:relay/services/engine/engine_service.dart';
import 'package:relay/services/secure_storage/session_store.dart';

import '../../services/engine/engine_service_test.dart';
import '../../support/chat_fakes.dart';
import '../../support/contact_fakes.dart';
import '../../support/chat_info_fakes.dart';
import '../../support/fakes.dart';
import '../../support/reminder_fakes.dart';
import '../../support/saved_messages_fake.dart';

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
  '/conversations/c-1/info',
  '/conversations/c-1/reported',
  AppRoutes.you,
  AppRoutes.devices,
  AppRoutes.settings,
  AppRoutes.blockedPeople,
  AppRoutes.deleteAccount,
  AppRoutes.licenses,
  AppRoutes.reminders,
  '/reminders?open=r-1',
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
        savedMessagesRepositoryProvider.overrideWithValue(
          FakeSavedMessagesRepository(),
        ),
        contactsRepositoryProvider.overrideWithValue(contacts),
        devicesRepositoryProvider.overrideWithValue(FakeDevicesRepository()),
        profileRepositoryProvider.overrideWithValue(FakeProfileRepository()),
        settingsRepositoryProvider.overrideWithValue(FakeSettingsRepository()),
        ...reminderOverrides(FakeRemindersRepository()),
        if (engine != null) engineServiceProvider.overrideWithValue(engine),
      ],
    );
  }

  final FakeAuthRepository auth;
  final FakeSessionStore store;
  final FakeChatRepository chat;
  final contacts = FakeContactsRepository();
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

/// Holds session reads while [readGate] is set, and fails on demand.
class _GatedStore extends FakeSessionStore {
  Completer<void>? readGate;
  bool readFails = false;
  bool addressReadFails = false;
  bool writeFails = false;

  @override
  Future<String?> readServerUrl() async {
    if (addressReadFails) throw StateError('storage');
    return super.readServerUrl();
  }

  @override
  Future<StoredSession?> readSession() async {
    await readGate?.future;
    if (readFails) throw StateError('storage');
    return super.readSession();
  }

  @override
  Future<void> writeSession(StoredSession value) async {
    if (writeFails) throw StateError('storage');
    return super.writeSession(value);
  }
}

/// A store whose session reads work while its saved-address read can fail.
class _FailingAddressReadStore extends FakeSessionStore {
  bool readFails = false;

  @override
  Future<String?> readServerUrl() async {
    if (readFails) throw StateError('keychain locked');
    return super.readServerUrl();
  }
}

/// A store whose reads fail until [readFails] is cleared, like a locked
/// keychain, while deletes still work.
class _FailingStartupReadStore extends FakeSessionStore {
  bool readFails = false;

  @override
  Future<StoredSession?> readSession() async {
    if (readFails) throw StateError('keychain locked');
    return super.readSession();
  }

  @override
  Future<String?> readServerUrl() async {
    if (readFails) throw StateError('keychain locked');
    return super.readServerUrl();
  }
}

/// An engine that kept a signed-in session with an expired access token, and
/// its server: a refresh token works once, and presenting a used one revokes
/// the session (ADR-017).
class _SignedInEngineBridge extends FakeEngineBridge {
  StoredSession? _held;
  bool _accessValid = false;
  int rotations = 0;
  final Set<String> _spent = {};
  bool familyRevoked = false;
  bool socketOpen = false;

  /// The one refresh token the server accepts.
  late String validToken;

  SessionIdentity? get heldIdentity => _held?.identity;

  void hold(StoredSession session) {
    validToken = session.refreshToken;
    _held = session;
    emit(EngineSessionEvent.rotated(session));
  }

  /// Rotates the supplied session, or the held one when this engine has spent
  /// the supplied token itself, like `AccountService::restore`.
  StoredSession restore(StoredSession session) {
    final held = _held;
    final known =
        held != null &&
        held.identity == session.identity &&
        _spent.contains(session.refreshToken);
    if (!known) _held = session;
    _accessValid = false;
    return _refresh();
  }

  StoredSession _refresh() {
    final held = _held!;
    if (familyRevoked || held.refreshToken != validToken) {
      familyRevoked = true;
      socketOpen = false;
      _held = null;
      emit(const EngineSessionEvent.signedOut());
      throw const RelayFailure(RelayErrorCode.tokenReused);
    }
    _spent.add(held.refreshToken);
    validToken = 'rotated-${++rotations}';
    final next = _held = sampleSession(refreshToken: validToken);
    _accessValid = true;
    emit(EngineSessionEvent.rotated(next));
    return next;
  }

  /// Drops the credentials, like `EngineRuntime::shutdown`.
  @override
  Future<void> shutdown() {
    _held = null;
    socketOpen = false;
    return super.shutdown();
  }

  @override
  void pause() {
    super.pause();
    socketOpen = false;
  }

  /// Restarts the chat driver, which refreshes before it connects when the
  /// access token has expired.
  @override
  void resume() {
    super.resume();
    if (_held == null) return;
    if (!_accessValid) _refresh();
    socketOpen = true;
  }
}

class _EngineAuthRepository extends FakeAuthRepository {
  _EngineAuthRepository(this._engine);

  final _SignedInEngineBridge _engine;

  @override
  Future<StoredSession> restore({
    required String serverUrl,
    required StoredSession session,
    required bool Function() isCurrent,
  }) async {
    await super.restore(
      serverUrl: serverUrl,
      session: session,
      isCurrent: isCurrent,
    );
    return _engine.restore(session);
  }

  /// Asks the engine itself, attached or not; a stopped one has no account.
  @override
  Future<SessionIdentity?> signedInIdentity() async {
    if (_engine.state == FakeEngineState.stopped) {
      throw const RelayFailure(RelayErrorCode.invalidInput, 'invalid state');
    }
    return _engine.heldIdentity;
  }
}

_App _signedIn() => _App(store: FakeSessionStore()..session = sampleSession());

void main() {
  for (final eventFirst in [true, false]) {
    testWidgets(
      'deletion banner survives sign-out order $eventFirst and next sign-in',
      (tester) async {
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
        bridge.emit(EngineSessionEvent.rotated(sampleSession()));
        await tester.pump();
        await engine.flushEvents();
        final gate = Completer<void>();
        app.auth.deletionGate = gate;
        final controller = app.container.read(
          sessionControllerProvider.notifier,
        );
        final deletion = controller.deleteAccount('password');
        if (eventFirst) {
          bridge.emit(const EngineSessionEvent.signedOut());
          await tester.pump();
          await engine.flushEvents();
        }
        gate.complete();
        await deletion;
        if (!eventFirst) {
          bridge.emit(const EngineSessionEvent.signedOut());
          await tester.pump();
          await engine.flushEvents();
        }
        await tester.pumpAndSettle();
        expect(app.location, AppRoutes.welcome);
        expect(find.text('Your account was deleted.'), findsOneWidget);
        await controller.login(
          serverUrl: 'http://127.0.0.1:8080',
          handle: 'alice',
          password: 'password123',
        );
        await tester.pumpAndSettle();
        expect(find.text('Your account was deleted.'), findsNothing);
        expect(
          app.container.read(sessionControllerProvider).accountDeleted,
          isFalse,
        );
      },
    );
  }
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

    test('CI-27, CI-28, CI-29 only a page over it may follow a chat', () {
      for (final location in [
        '/conversations/c-1/info/x',
        '/conversations/c-1/info/',
        '/conversations/c-1/infos',
        '/conversations/c-1/INFO',
        '/conversations//info',
        '/conversations/c-1/reported/x',
        '/conversations/c-1/report',
        '/conversations//reported',
      ]) {
        expect(
          _redirect(SessionStatus.signedIn, location),
          AppRoutes.chats,
          reason: location,
        );
      }
      for (final location in [
        '/conversations/info',
        '/conversations/info/info',
        // One chat with a slash in its id, which this phone doesn't know.
        '/conversations/c-1%2Finfo',
      ]) {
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
        '/conversations/c-1/info': ChatInfoScreen,
        AppRoutes.you: YouScreen,
        AppRoutes.devices: DevicesScreen,
        AppRoutes.settings: SettingsScreen,
        AppRoutes.blockedPeople: BlockedPeopleScreen,
        AppRoutes.deleteAccount: DeleteAccountScreen,
        AppRoutes.licenses: LicensesScreen,
        AppRoutes.reminders: RemindersScreen,
        '/reminders?open=r-1': RemindersScreen,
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

    testWidgets('settings opens account deletion', (tester) async {
      final app = _signedIn();
      await app.pump(tester);
      app.router.go(AppRoutes.settings);
      await tester.pumpAndSettle();
      await tester.ensureVisible(find.text('Delete account'));
      await tester.tap(find.text('Delete account'));
      await tester.pumpAndSettle();
      expect(app.location, AppRoutes.deleteAccount);
      expect(find.byType(DeleteAccountScreen), findsOneWidget);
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
      'a failed startup address read reaches restore and retry signs in on the saved server',
      (tester) async {
        const saved = 'http://192.168.1.10:8080';
        final bridge = FakeEngineBridge();
        final store = _FailingStartupReadStore()
          ..readFails = true
          ..serverUrl = saved
          ..session = sampleSession(serverUrl: saved);
        final engine = EngineService(
          bridge: bridge,
          sessionStore: store,
          platform: 'android',
        );
        addTearDown(engine.dispose);
        await engine.ensureStarted();
        expect(bridge.startedUrls, isEmpty);
        expect(engine.currentServerUrl, isNull);

        final app = _App(store: store, engine: engine);
        await app.pump(tester);

        expect(app.location, AppRoutes.restore);
        expect(find.byType(RestoreScreen), findsOneWidget);
        expect(find.widgetWithText(FilledButton, 'Try again'), findsOneWidget);
        expect(find.text('Sign out'), findsOneWidget);
        expect(app.auth.restoreCalls, 0);
        expect(bridge.startedUrls, isEmpty);

        store.readFails = false;
        await tester.tap(find.widgetWithText(FilledButton, 'Try again'));
        await tester.pumpAndSettle();

        expect(app.location, AppRoutes.chats);
        expect(app.auth.restoreCalls, 1);
        expect(bridge.startedUrls, [saved]);
        expect(engine.currentServerUrl, saved);
      },
    );

    testWidgets('sign out works from a startup read failure', (tester) async {
      final bridge = FakeEngineBridge();
      final store = _FailingStartupReadStore()
        ..readFails = true
        ..serverUrl = 'http://127.0.0.1:8080'
        ..session = sampleSession();
      final engine = EngineService(
        bridge: bridge,
        sessionStore: store,
        platform: 'android',
      );
      addTearDown(engine.dispose);
      await engine.ensureStarted();
      final app = _App(store: store, engine: engine);
      await app.pump(tester);
      expect(app.location, AppRoutes.restore);

      await tester.tap(find.text('Sign out'));
      await tester.pumpAndSettle();
      await tester.tap(
        find.descendant(
          of: find.byType(AlertDialog),
          matching: find.widgetWithText(TextButton, 'Sign out'),
        ),
      );
      await tester.pumpAndSettle();

      expect(app.location, AppRoutes.welcome);
      expect(find.byType(WelcomeScreen), findsOneWidget);
      expect(store.session, isNull);
      expect(bridge.startedUrls, isEmpty);
    });

    testWidgets(
      'an address-only startup read failure without a session reaches restore and retry opens Welcome on the saved server',
      (tester) async {
        const saved = 'http://192.168.1.10:8080';
        final bridge = FakeEngineBridge();
        final store = _FailingAddressReadStore()
          ..readFails = true
          ..serverUrl = saved;
        final engine = EngineService(
          bridge: bridge,
          sessionStore: store,
          platform: 'android',
        );
        addTearDown(engine.dispose);
        await engine.ensureStarted();
        expect(bridge.startedUrls, isEmpty);
        expect(engine.currentServerUrl, isNull);

        final app = _App(store: store, engine: engine);
        await app.pump(tester);

        expect(app.location, AppRoutes.restore);
        expect(find.byType(RestoreScreen), findsOneWidget);
        expect(find.widgetWithText(FilledButton, 'Try again'), findsOneWidget);
        expect(find.text('Sign out'), findsOneWidget);
        expect(app.auth.restoreCalls, 0);
        expect(app.auth.loginCalls, 0);
        expect(app.auth.registerCalls, 0);
        expect(bridge.startedUrls, isEmpty);

        store.readFails = false;
        await tester.tap(find.widgetWithText(FilledButton, 'Try again'));
        await tester.pumpAndSettle();

        expect(app.location, AppRoutes.welcome);
        expect(find.byType(WelcomeScreen), findsOneWidget);
        expect(
          app.container.read(sessionControllerProvider).serverConfigured,
          isTrue,
        );
        expect(bridge.startedUrls, [saved]);
        expect(engine.currentServerUrl, saved);
        expect(find.text('Server: 192.168.1.10:8080'), findsOneWidget);
        expect(app.auth.loginCalls, 0);

        await tester.tap(find.text('I already have an account'));
        await tester.pumpAndSettle();
        expect(app.location, AppRoutes.signIn);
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
        expect(app.auth.loginCalls, 1);
        expect(app.auth.lastServerUrl, saved);
      },
    );

    testWidgets(
      'sign out works from an address-only startup read failure while reads fail',
      (tester) async {
        const saved = 'http://192.168.1.10:8080';
        final bridge = FakeEngineBridge();
        final store = _FailingAddressReadStore()
          ..readFails = true
          ..serverUrl = saved;
        final engine = EngineService(
          bridge: bridge,
          sessionStore: store,
          platform: 'android',
        );
        addTearDown(engine.dispose);
        await engine.ensureStarted();
        final app = _App(store: store, engine: engine);
        await app.pump(tester);
        expect(app.location, AppRoutes.restore);

        await tester.tap(find.text('Sign out'));
        await tester.pumpAndSettle();
        await tester.tap(
          find.descendant(
            of: find.byType(AlertDialog),
            matching: find.widgetWithText(TextButton, 'Sign out'),
          ),
        );
        await tester.pumpAndSettle();

        expect(app.location, AppRoutes.welcome);
        expect(find.byType(WelcomeScreen), findsOneWidget);
        expect(store.session, isNull);
        expect(app.auth.logoutCalls, 0);
        expect(bridge.startedUrls, isEmpty);
      },
    );

    testWidgets(
      'an address-only startup read failure with a stored session reaches restore and retry signs in',
      (tester) async {
        const saved = 'http://192.168.1.10:8080';
        final bridge = FakeEngineBridge();
        final store = _FailingAddressReadStore()
          ..readFails = true
          ..serverUrl = saved
          ..session = sampleSession(serverUrl: saved);
        final engine = EngineService(
          bridge: bridge,
          sessionStore: store,
          platform: 'android',
        );
        addTearDown(engine.dispose);
        await engine.ensureStarted();
        expect(bridge.startedUrls, isEmpty);
        expect(engine.currentServerUrl, isNull);

        final app = _App(store: store, engine: engine);
        await app.pump(tester);

        expect(app.location, AppRoutes.restore);
        expect(find.byType(RestoreScreen), findsOneWidget);
        expect(app.auth.restoreCalls, 0);
        expect(store.session, isNotNull);
        expect(bridge.startedUrls, isEmpty);

        store.readFails = false;
        await tester.tap(find.widgetWithText(FilledButton, 'Try again'));
        await tester.pumpAndSettle();

        expect(app.location, AppRoutes.chats);
        expect(app.auth.restoreCalls, 1);
        expect(bridge.startedUrls, [saved]);
        expect(engine.currentServerUrl, saved);
      },
    );

    testWidgets(
      'sign out after a recovered address read and a failed restore shows the server on Welcome',
      (tester) async {
        const saved = 'http://192.168.1.10:8080';
        final store = _FailingAddressReadStore()
          ..readFails = true
          ..serverUrl = saved
          ..session = sampleSession(serverUrl: saved);
        final engine = EngineService(
          bridge: FakeEngineBridge(),
          sessionStore: store,
          platform: 'android',
        );
        addTearDown(engine.dispose);
        await engine.ensureStarted();
        final app = _App(store: store, engine: engine);
        await app.pump(tester);
        expect(app.location, AppRoutes.restore);

        store.readFails = false;
        app.auth.failures['restore'] = const RelayFailure(
          RelayErrorCode.internal,
        );
        await tester.tap(find.widgetWithText(FilledButton, 'Try again'));
        await tester.pumpAndSettle();
        expect(app.location, AppRoutes.restore);
        expect(app.auth.restoreCalls, 1);
        expect(engine.currentServerUrl, saved);

        await tester.tap(find.text('Sign out'));
        await tester.pumpAndSettle();
        await tester.tap(
          find.descendant(
            of: find.byType(AlertDialog),
            matching: find.widgetWithText(TextButton, 'Sign out'),
          ),
        );
        await tester.pumpAndSettle();

        expect(app.location, AppRoutes.welcome);
        expect(store.session, isNull);
        expect(find.text('Server: 192.168.1.10:8080'), findsOneWidget);
      },
    );

    testWidgets(
      'restored session redirects to chats and sign out returns to welcome',
      (tester) async {
        final app = _signedIn();
        await app.pump(tester);
        expect(app.location, AppRoutes.chats);

        await tester.tap(find.byType(RelayAvatarButton));
        await tester.pumpAndSettle();
        expect(find.text('@alice'), findsOneWidget);

        await tester.ensureVisible(find.text('Settings'));
        await tester.pumpAndSettle();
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

  group('report sent (design/12 §2, ADR-072)', () {
    const chat = '/conversations/c-1';
    const reported = '$chat/reported';

    testWidgets('it shows the answer it was opened with, also after a router '
        'refresh, and Back gives the chat', (tester) async {
      final app = _signedIn();
      await app.pump(tester);
      for (final (blocked, text) in [
        (true, 'This person is blocked: '),
        (false, 'This person is not blocked: '),
      ]) {
        app.router.go(chat);
        await tester.pumpAndSettle();
        unawaited(app.router.push<void>(reported, extra: blocked));
        await tester.pumpAndSettle();
        app.router.refresh();
        await tester.pumpAndSettle();
        expect(app.location, reported);
        expect(find.textContaining(text), findsOneWidget);
        await tester.tap(find.byTooltip('Back'));
        await tester.pumpAndSettle();
        expect(app.location, chat);
      }
    });

    testWidgets('a link holds no answer and gives the chat', (tester) async {
      final app = _signedIn();
      await app.pump(tester);
      for (final open in [
        () => app.router.go(reported),
        () => unawaited(app.router.push<void>(reported)),
        () => unawaited(app.router.push<void>(reported, extra: 'yes')),
      ]) {
        app.router.go(AppRoutes.chats);
        await tester.pumpAndSettle();
        open();
        await tester.pumpAndSettle();
        expect(app.location, chat);
        expect(find.byType(ReportSentScreen), findsNothing);
      }
    });
  });

  group('chat info (design/12 §2)', () {
    const chat = '/conversations/c-1';
    const info = '$chat/info';

    /// Chats, then the chat, then its info page, as a user gets there.
    Future<void> openInfo(WidgetTester tester, _App app) async {
      await tester.tap(find.text('@alice'));
      await tester.pumpAndSettle();
      expect(app.location, chat);
      await tester.tap(find.bySemanticsLabel('Chat info for @alice'));
      await tester.pumpAndSettle();
      expect(app.location, info);
      expect(find.byType(ChatInfoScreen), findsOneWidget);
    }

    Future<(_App, FakeEngineBridge, EngineService, _FailingSessionStore)>
    openWithEngine(WidgetTester tester) async {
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
      return (app, bridge, engine, store);
    }

    testWidgets('CI-32 opened directly, back gives this chat, then Chats', (
      tester,
    ) async {
      final app = _signedIn();
      await app.pump(tester);
      for (final back in [
        () => tester.tap(find.byTooltip('Back')),
        () => tester.binding.handlePopRoute(),
      ]) {
        app.router.go(info);
        await tester.pumpAndSettle();
        expect(app.location, info);
        await back();
        await tester.pumpAndSettle();
        expect(app.location, chat);
        expect(find.byType(ConversationScreen), findsOneWidget);
        await back();
        await tester.pumpAndSettle();
        expect(app.location, AppRoutes.chats);
      }
    });

    testWidgets('CI-33 it shows the chat of its path', (tester) async {
      final app = _signedIn();
      app.chat.conversations = [
        conversation(),
        conversation(id: 'c-2', peerHandle: 'bob'),
      ];
      await app.pump(tester);
      await openInfo(tester, app);
      app.router.go('/conversations/c-2/info');
      await tester.pumpAndSettle();
      expect(find.text('@bob'), findsOneWidget);
      expect(find.text('@alice'), findsNothing);
    });

    testWidgets('CI-29 an encoded slash is a chat this phone does not know', (
      tester,
    ) async {
      final app = _signedIn();
      await app.pump(tester);
      app.router.go('/conversations/c-1%2Finfo');
      await tester.pumpAndSettle();
      expect(tester.takeException(), isNull);
      expect(find.byType(ConversationScreen), findsOneWidget);
      expect(find.byType(ChatInfoScreen), findsNothing);
      expect(find.text('Chat'), findsWidgets);
      expect(find.byTooltip('More chat options'), findsNothing);

      app.router.go('$info/');
      await tester.pumpAndSettle();
      expect(tester.takeException(), isNull);
      expect(app.location, isNot(contains('c-1%2F')));
    });

    testWidgets('CI-66 and (e): the credentials warning shows here, and the '
        'header still works after that router refresh', (tester) async {
      final (app, bridge, engine, store) = await openWithEngine(tester);
      await openInfo(tester, app);
      final page = tester.element(find.byType(ChatInfoScreen));
      const warning =
          'Your sign-in could not be saved on this device; '
          'you may need to sign in again next time.';
      expect(find.text(warning), findsNothing);

      Future<void> rotate(String token, {required bool fails}) async {
        store.failWrite = fails;
        bridge.emit(
          EngineSessionEvent.rotated(sampleSession(refreshToken: token)),
        );
        await engine.flushEvents();
        await tester.pumpAndSettle();
      }

      await rotate('unsaved', fails: true);
      expect(app.location, info);
      expect(find.text(warning), findsOneWidget);
      expect(
        tester.getRect(find.text(warning)).top,
        greaterThan(tester.getRect(find.byType(AppBar)).bottom),
      );
      expect(tester.element(find.byType(ChatInfoScreen)), same(page));

      for (var round = 0; round < 2; round += 1) {
        await tester.tap(find.byTooltip('Back'));
        await tester.pumpAndSettle();
        expect(app.location, chat);
        await rotate('round-$round', fails: round.isOdd);
        await tester.tap(find.bySemanticsLabel('Chat info for @alice'));
        await tester.pumpAndSettle();
        expect(app.location, info);
        expect(
          find.byType(ChatInfoScreen, skipOffstage: false),
          findsOneWidget,
        );
      }
      await tester.tap(find.byTooltip('Back'));
      await tester.pumpAndSettle();
      await tester.tap(find.byTooltip('More chat options'));
      await tester.pumpAndSettle();
      await tester.tap(find.text('Chat info'));
      await tester.pumpAndSettle();
      expect(app.location, info);
    });

    for (final menu in [false, true]) {
      testWidgets(
        '${menu ? 'CI-55 with the options open' : 'CI-100 on the '
                  'page'}: a remote sign-out leaves for Welcome',
        (tester) async {
          final (app, bridge, _, _) = await openWithEngine(tester);
          if (menu) {
            app.router.go(chat);
            await tester.pumpAndSettle();
            await tester.tap(find.byTooltip('More chat options'));
            await tester.pumpAndSettle();
            expect(find.text('Chat options'), findsOneWidget);
          } else {
            await openInfo(tester, app);
          }

          bridge.emit(const EngineSessionEvent.signedOut());
          await tester.pumpAndSettle();
          expect(tester.takeException(), isNull);
          expect(app.location, AppRoutes.welcome);
          expect(
            find.text(
              'This device was signed out. Sign in again to keep chatting.',
            ),
            findsOneWidget,
          );
          expect(find.text('Chat options'), findsNothing);
          expect(find.textContaining('@alice'), findsNothing);
          expect(app.router.canPop(), isFalse);
        },
      );
    }

    testWidgets('CI-103 a replaced connection keeps the page and copying', (
      tester,
    ) async {
      final app = _signedIn();
      await app.pump(tester);
      await openInfo(tester, app);
      final copied = captureClipboard(tester);
      app.chat.setPhase(ConnectionPhase.replaced);
      await tester.pumpAndSettle(const Duration(seconds: 3));
      const strip = 'This device connected elsewhere. Tap to reconnect.';
      expect(app.location, info);
      expect(find.text(strip), findsNothing);
      await tester.tap(find.text('Copy username'));
      await tester.pumpAndSettle();
      expect(copied, ['alice']);
      await tester.tap(find.byTooltip('Back'));
      await tester.pumpAndSettle(const Duration(seconds: 3));
      expect(find.text(strip), findsOneWidget);
    });

    testWidgets('CI-105 an update that is required closes it', (tester) async {
      final app = _signedIn();
      await app.pump(tester);
      await openInfo(tester, app);
      app.chat.setPhase(ConnectionPhase.updateRequired);
      await tester.pumpAndSettle();
      expect(app.location, AppRoutes.updateRequired);
      expect(find.byType(ChatInfoScreen), findsNothing);
      expect(app.router.canPop(), isFalse);
    });

    testWidgets('CI-108 the chat is gone when the page is opened again', (
      tester,
    ) async {
      final app = _signedIn();
      await app.pump(tester);
      await openInfo(tester, app);
      app.chat.conversations = const [];
      app.router.go(AppRoutes.chats);
      await tester.pumpAndSettle();
      app.router.go(info);
      await tester.pumpAndSettle();
      expect(tester.takeException(), isNull);
      expect(find.text('Chat unavailable.'), findsOneWidget);
      await tester.tap(find.byTooltip('Back'));
      await tester.pumpAndSettle();
      expect(app.location, chat);
      expect(find.byTooltip('More chat options'), findsNothing);
    });

    testWidgets('CI-109, CI-110 a start of the app on the page ends on Chats', (
      tester,
    ) async {
      final app = _signedIn();
      app.auth.restoreGate = Completer<void>();
      await app.pump(tester, settle: false);
      app.router.go(info);
      await tester.pump();
      expect(app.location, AppRoutes.boot);
      app.auth.restoreGate!.complete();
      await tester.pumpAndSettle();
      expect(app.location, AppRoutes.chats);
      expect(find.byType(ChatInfoScreen), findsNothing);
      expect(tester.takeException(), isNull);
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
      // Nothing was held, so signing in changes nothing in the engine.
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

  group('reopening on an engine left paused by Back (UIA-037, CE-047)', () {
    late FakeEngineBridge bridge;
    late _GatedStore store;
    late FakeAuthRepository auth;
    late EngineService engine;

    void lifecycle(WidgetTester tester, List<AppLifecycleState> states) =>
        states.forEach(tester.binding.handleAppLifecycleStateChanged);

    void background(WidgetTester tester) => lifecycle(tester, [
      AppLifecycleState.inactive,
      AppLifecycleState.hidden,
      AppLifecycleState.paused,
    ]);

    void foreground(WidgetTester tester) => lifecycle(tester, [
      AppLifecycleState.hidden,
      AppLifecycleState.inactive,
      AppLifecycleState.resumed,
    ]);

    /// Every resume the app sent, accepted or refused.
    int resumes() => [
      ...bridge.calls,
      ...bridge.refusedCalls,
    ].where((call) => call == 'resume').length;

    SessionStatus status(_App app) =>
        app.container.read(sessionControllerProvider).status;

    Future<void> signIn(
      WidgetTester tester,
      _App app, {
      String serverUrl = 'http://127.0.0.1:8080',
    }) async {
      final login = app.container
          .read(sessionControllerProvider.notifier)
          .login(
            serverUrl: serverUrl,
            handle: 'alice',
            password: 'password123',
          );
      // Switching servers cancels a native stream, which completes outside the
      // test's fake clock.
      await tester.runAsync(() => Future<void>.delayed(Duration.zero));
      await tester.pump();
      await login;
      await tester.pumpAndSettle();
      expect(app.location, AppRoutes.chats);
    }

    setUp(() {
      bridge = FakeEngineBridge();
      store = _GatedStore()
        ..serverUrl = 'http://127.0.0.1:8080'
        ..session = sampleSession();
      auth = FakeAuthRepository();
    });

    /// The process as Android Back leaves it, and the next activity's service.
    Future<_App> reopen(
      WidgetTester tester, {
      required AppLifecycleState state,
      bool started = true,
    }) async {
      final first = EngineService(
        bridge: bridge,
        sessionStore: store,
        platform: 'android',
      );
      addTearDown(first.dispose);
      await first.ensureStarted();
      final held = bridge;
      if (held is _SignedInEngineBridge) {
        held.hold(store.session!);
        await first.flushEvents();
      }
      first.pause();

      engine = EngineService(
        bridge: bridge,
        sessionStore: store,
        platform: 'android',
      );
      addTearDown(engine.dispose);
      if (started) await engine.ensureStarted();
      tester.binding.handleAppLifecycleStateChanged(state);
      expect(bridge.state, FakeEngineState.paused);
      return _App(store: store, engine: engine, auth: auth);
    }

    testWidgets('in the foreground the restored session resumes it', (
      tester,
    ) async {
      final app = await reopen(tester, state: AppLifecycleState.resumed);
      await app.pump(tester);
      expect(app.location, AppRoutes.chats);
      expect(bridge.state, FakeEngineState.running);
      expect(resumes(), 1);
    });

    testWidgets('restored before the foreground, onResume resumes it', (
      tester,
    ) async {
      final app = await reopen(tester, state: AppLifecycleState.inactive);
      await app.pump(tester);
      expect(app.location, AppRoutes.chats);
      expect(resumes(), 0);

      lifecycle(tester, [AppLifecycleState.resumed]);
      expect(bridge.state, FakeEngineState.running);
      expect(resumes(), 1);
    });

    testWidgets('left again before the restore ends, it stays paused', (
      tester,
    ) async {
      final gate = auth.restoreGate = Completer<void>();
      final app = await reopen(tester, state: AppLifecycleState.inactive);
      await app.pump(tester, settle: false);
      lifecycle(tester, [AppLifecycleState.resumed]);
      background(tester);
      // The pause is not deferred: it reached the engine, already paused.
      expect(bridge.refusedCalls, ['pause']);
      gate.complete();
      await tester.pumpAndSettle();
      expect(status(app), SessionStatus.signedIn);
      expect(bridge.state, FakeEngineState.paused);
      expect(resumes(), 0);

      foreground(tester);
      expect(bridge.state, FakeEngineState.running);
      expect(resumes(), 1);
    });

    // Every way a restore ends while the app is already in the foreground.
    for (final (name, arrange, settled) in [
      ('success', () {}, SessionStatus.signedIn),
      (
        'offline with the retained session',
        () {
          auth.failures['restore'] = const RelayFailure(RelayErrorCode.network);
          auth.engineIdentity = sampleSession().identity;
        },
        SessionStatus.signedIn,
      ),
      (
        'rejected credentials',
        () => auth.failures['restore'] = const RelayFailure(
          RelayErrorCode.tokenReused,
        ),
        SessionStatus.signedOut,
      ),
      (
        'no stored session',
        () => store.session = null,
        SessionStatus.signedOut,
      ),
      (
        'a storage error',
        () => store.readFails = true,
        SessionStatus.restoreFailed,
      ),
      (
        'a session of another server',
        () => store.session = sampleSession(serverUrl: 'http://other'),
        SessionStatus.signedOut,
      ),
      (
        'an error with no session kept',
        () => auth.failures['restore'] = const RelayFailure(
          RelayErrorCode.internal,
        ),
        SessionStatus.restoreFailed,
      ),
      (
        'a timeout',
        () => auth.restoreGate = Completer<void>(),
        SessionStatus.restoreFailed,
      ),
    ]) {
      testWidgets('onResume waits for the restore: $name', (tester) async {
        final app = await reopen(tester, state: AppLifecycleState.inactive);
        final read = store.readGate = Completer<void>();
        arrange();
        await app.pump(tester, settle: false);
        lifecycle(tester, [AppLifecycleState.resumed]);
        expect(status(app), SessionStatus.unknown);
        expect(resumes(), 0);

        read.complete();
        await tester.pump();
        await tester.pump(SessionController.restoreTimeout);
        await tester.pumpAndSettle();
        expect(status(app), settled);

        if (settled == SessionStatus.restoreFailed) {
          // The retry presents the stored token again, so it is still held.
          background(tester);
          foreground(tester);
          expect(resumes(), 0);
          store.readFails = false;
          auth
            ..failures.clear()
            ..restoreGate = null;
          await app.container
              .read(sessionControllerProvider.notifier)
              .restore();
          await tester.pumpAndSettle();
        } else if (settled == SessionStatus.signedOut) {
          expect(resumes(), 0);
          await signIn(tester, app);
        }
        expect(app.location, AppRoutes.chats);
        expect(bridge.state, FakeEngineState.running);
        expect(resumes(), 1);
      });
    }

    testWidgets('a resume before the engine is attached is not lost', (
      tester,
    ) async {
      store.session = null;
      final app = await reopen(
        tester,
        state: AppLifecycleState.inactive,
        started: false,
      );
      await app.pump(tester);
      lifecycle(tester, [AppLifecycleState.resumed]);
      expect(bridge.state, FakeEngineState.paused);

      await signIn(tester, app);
      expect(bridge.state, FakeEngineState.running);
    });

    testWidgets('a retained session survives onResume during its restore', (
      tester,
    ) async {
      final signedIn = _SignedInEngineBridge();
      bridge = signedIn;
      final gate = Completer<void>();
      auth = _EngineAuthRepository(signedIn)..restoreGate = gate;
      final app = await reopen(tester, state: AppLifecycleState.inactive);
      await app.pump(tester, settle: false);
      await tester.pump();
      // The app has read the stored token and is about to present it.
      expect(auth.restoreCalls, 1);
      lifecycle(tester, [AppLifecycleState.resumed]);
      await tester.pump();

      gate.complete();
      await tester.pumpAndSettle();
      expect(signedIn.familyRevoked, isFalse);
      expect(signedIn.rotations, 1);
      expect(app.location, AppRoutes.chats);
      expect(signedIn.socketOpen, isTrue);
      expect(resumes(), 1);
      // The next start presents the token the server expects.
      expect(store.session?.refreshToken, signedIn.validToken);
    });

    testWidgets('a retained session survives onResume during a retry', (
      tester,
    ) async {
      final signedIn = _SignedInEngineBridge();
      bridge = signedIn;
      auth = _EngineAuthRepository(signedIn)..restoreGate = Completer<void>();
      final app = await reopen(tester, state: AppLifecycleState.resumed);
      await app.pump(tester, settle: false);
      await tester.pump(SessionController.restoreTimeout);
      await tester.pumpAndSettle();
      expect(status(app), SessionStatus.restoreFailed);

      final gate = auth.restoreGate = Completer<void>();
      final retry = app.container
          .read(sessionControllerProvider.notifier)
          .restore();
      await tester.pump();
      expect(auth.restoreCalls, 2);
      background(tester);
      foreground(tester);
      await tester.pump();

      gate.complete();
      await retry;
      await tester.pumpAndSettle();
      expect(signedIn.familyRevoked, isFalse);
      expect(signedIn.rotations, 1);
      expect(app.location, AppRoutes.chats);
      expect(signedIn.socketOpen, isTrue);
      expect(store.session?.refreshToken, signedIn.validToken);
    });

    /// Reopens on an engine that still holds its session, with the failing
    /// reads set by [arrange], and signs out from the restore screen.
    Future<(_App, _SignedInEngineBridge)> signOutFromRestore(
      WidgetTester tester,
      void Function() arrange,
    ) async {
      final signedIn = _SignedInEngineBridge();
      bridge = signedIn;
      auth = _EngineAuthRepository(signedIn);
      final app = await reopen(
        tester,
        state: AppLifecycleState.resumed,
        started: false,
      );
      arrange();
      await engine.ensureStarted();
      await app.pump(tester);
      expect(app.location, AppRoutes.restore);
      expect(signedIn.heldIdentity, isNotNull);

      await tester.tap(find.text('Sign out'));
      await tester.pumpAndSettle();
      await tester.tap(
        find.descendant(
          of: find.byType(AlertDialog),
          matching: find.widgetWithText(TextButton, 'Sign out'),
        ),
      );
      // Ending an attached engine cancels a native stream, which completes
      // outside the test's fake clock.
      await tester.runAsync(() => Future<void>.delayed(Duration.zero));
      await tester.pumpAndSettle();
      expect(app.location, AppRoutes.welcome);
      expect(store.session, isNull);
      return (app, signedIn);
    }

    for (final (name, serverUrl) in [
      ('the same server', 'http://127.0.0.1:8080'),
      ('another server', 'http://127.0.0.1:9090'),
    ]) {
      testWidgets('signed out while the address is unreadable, saving $name '
          'does not sign in again', (tester) async {
        final (app, signedIn) = await signOutFromRestore(
          tester,
          () => store.addressReadFails = true,
        );
        store.addressReadFails = false;

        final saved = await app.container
            .read(sessionControllerProvider.notifier)
            .saveServerUrl(serverUrl);
        await engine.flushEvents();
        await tester.pumpAndSettle();

        expect(saved, ServerSaveResult.saved);
        expect(store.session, isNull);
        expect(status(app), SessionStatus.signedOut);
        expect(app.location, AppRoutes.welcome);
        expect(signedIn.heldIdentity, isNull);
        expect(engine.currentServerUrl, serverUrl);
        expect(bridge.startedUrls.last, serverUrl);
        expect(store.serverUrl, serverUrl);
      });
    }

    for (final (name, addressReadFails) in [
      ('a started', false),
      ('an unattached', true),
    ]) {
      testWidgets('sign out ends $name engine when the session is unreadable', (
        tester,
      ) async {
        final (_, signedIn) = await signOutFromRestore(
          tester,
          () => store
            ..readFails = true
            ..addressReadFails = addressReadFails,
        );
        expect(signedIn.heldIdentity, isNull);
        expect(bridge.calls.where((call) => call == 'shutdown'), hasLength(1));
        expect(
          engine.currentServerUrl,
          addressReadFails ? isNull : store.serverUrl,
        );
      });
    }

    testWidgets('a held onResume still writes a rotation storage refused', (
      tester,
    ) async {
      auth.failures['restore'] = const RelayFailure(RelayErrorCode.internal);
      final app = await reopen(tester, state: AppLifecycleState.resumed);
      await app.pump(tester);
      expect(status(app), SessionStatus.restoreFailed);
      store.writeFails = true;
      bridge.emit(
        EngineSessionEvent.rotated(sampleSession(refreshToken: 'rotated')),
      );
      // Every retry of the first write.
      for (final delay in EngineService.persistRetryDelays) {
        await tester.pump(delay);
      }
      await tester.pump();
      expect(engine.credentialsUnsaved, isTrue);

      store.writeFails = false;
      background(tester);
      foreground(tester);
      await tester.pumpAndSettle();
      expect(store.session?.refreshToken, 'rotated');
      expect(engine.credentialsUnsaved, isFalse);
      expect(resumes(), 0);
    });

    testWidgets('a sign-in to another server resumes a held onResume', (
      tester,
    ) async {
      final gate = auth.restoreGate = Completer<void>();
      final app = await reopen(tester, state: AppLifecycleState.resumed);
      await app.pump(tester, settle: false);
      background(tester);
      foreground(tester);
      auth.failures['restore'] = const RelayFailure(RelayErrorCode.tokenReused);
      gate.complete();
      await tester.pumpAndSettle();
      expect(status(app), SessionStatus.signedOut);

      await signIn(tester, app, serverUrl: 'http://127.0.0.1:9090');
      expect(bridge.startedUrls.last, 'http://127.0.0.1:9090');
      expect(bridge.state, FakeEngineState.running);
    });

    testWidgets('a login that overtakes the restore resumes a held onResume', (
      tester,
    ) async {
      auth.restoreGate = Completer<void>();
      final app = await reopen(tester, state: AppLifecycleState.inactive);
      await app.pump(tester, settle: false);
      lifecycle(tester, [AppLifecycleState.resumed]);
      expect(resumes(), 0);
      await signIn(tester, app);
      expect(bridge.state, FakeEngineState.running);
      expect(resumes(), 1);
      await tester.pump(SessionController.restoreTimeout);
      expect(status(app), SessionStatus.signedIn);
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

        // 5. Blocked people (from Settings).
        await tester.ensureVisible(find.text('Settings'));
        await tester.pumpAndSettle();
        await tester.tap(find.text('Settings'));
        await tester.pumpAndSettle();
        await verifyRoute(
          route: AppRoutes.blockedPeople,
          screenType: BlockedPeopleScreen,
          backRoute: AppRoutes.settings,
          open: () async {
            await tester.ensureVisible(find.text('Blocked people'));
            await tester.pumpAndSettle();
            await tester.tap(find.text('Blocked people'));
            await tester.pumpAndSettle();
          },
        );

        // 6. Licenses (from Settings).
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
