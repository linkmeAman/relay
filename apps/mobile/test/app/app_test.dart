import 'dart:async';

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:relay/app/app.dart';
import 'package:relay/core/errors/relay_failure.dart';
import 'package:relay/features/auth/application/session_controller.dart';
import 'package:relay/features/auth/application/session_state.dart';
import 'package:relay/features/auth/data/auth_repository.dart';
import 'package:relay/features/auth/presentation/screens/welcome_screen.dart';
import 'package:relay/features/chat/application/chat_providers.dart';
import 'package:relay/features/chat/data/chat_repository.dart';
import 'package:relay/features/chat/presentation/screens/chats_screen.dart';
import 'package:relay/features/profile/data/profile_repository.dart';
import 'package:relay/services/engine/engine_service.dart';
import 'package:relay/services/secure_storage/session_store.dart';

import '../services/engine/engine_service_test.dart';
import '../support/chat_fakes.dart';
import '../support/fakes.dart';

const _server = 'http://127.0.0.1:8080';

/// The whole app over fakes, with the real session controller, so an unsent
/// text that outlives its account can't hide behind a test override.
class _App {
  final auth = FakeAuthRepository();
  final store = FakeSessionStore()..session = sampleSession();
  final chat = FakeChatRepository()..messages = {'c-1': const []};
  final bridge = FakeEngineBridge();
  late final EngineService engine = EngineService(
    bridge: bridge,
    sessionStore: store,
    platform: 'android',
  );
  late final ProviderContainer container = ProviderContainer(
    overrides: [
      authRepositoryProvider.overrideWithValue(auth),
      sessionStoreProvider.overrideWithValue(store),
      engineServiceProvider.overrideWithValue(engine),
      chatRepositoryProvider.overrideWithValue(chat),
      profileRepositoryProvider.overrideWithValue(FakeProfileRepository()),
    ],
  );

  SessionController get session =>
      container.read(sessionControllerProvider.notifier);

  /// Whether anything of the chat's composer is still in memory.
  bool get holdsText => container.read(composerProvider('c-1').exists);

  Future<void> login() => session.login(
    serverUrl: _server,
    handle: 'alice',
    password: 'password123',
  );
}

Future<_App> _pumpApp(WidgetTester tester) async {
  final app = _App();
  addTearDown(app.engine.dispose);
  addTearDown(app.container.dispose);
  await app.engine.ensureStarted();
  await tester.pumpWidget(
    UncontrolledProviderScope(
      container: app.container,
      child: const RelayApp(),
    ),
  );
  await tester.pumpAndSettle();
  expect(find.byType(ChatsScreen), findsOneWidget);
  return app;
}

Future<void> _openChat(WidgetTester tester) async {
  await tester.tap(find.text('@alice'));
  await tester.pumpAndSettle();
}

Future<void> _leaveChat(WidgetTester tester) async {
  await tester.tap(find.byTooltip('Back'));
  await tester.pumpAndSettle();
}

/// Types [text] into the chat and goes back to Chats.
Future<void> _writeAndLeave(WidgetTester tester, String text) async {
  await _openChat(tester);
  await tester.enterText(find.byType(TextField), text);
  await tester.pump();
  await _leaveChat(tester);
}

String _composerText(WidgetTester tester) =>
    tester.widget<TextField>(find.byType(TextField)).controller!.text;

void main() {
  group('unsent text ends with the account (UX-30)', () {
    testWidgets('signing out removes it, also for the same user', (
      tester,
    ) async {
      final app = await _pumpApp(tester);
      await _writeAndLeave(tester, 'Secret plan');

      await app.session.logout();
      await tester.pumpAndSettle();
      expect(find.byType(WelcomeScreen), findsOneWidget);
      expect(app.holdsText, isFalse);

      await app.login();
      await tester.pumpAndSettle();
      await _openChat(tester);
      expect(_composerText(tester), isEmpty);
    });

    testWidgets('signing out and in again without a frame between removes it', (
      tester,
    ) async {
      final app = await _pumpApp(tester);
      await _writeAndLeave(tester, 'Secret plan');

      await app.session.logout();
      await app.login();
      await tester.pumpAndSettle();
      await _openChat(tester);

      expect(_composerText(tester), isEmpty);
    });

    testWidgets('a forced sign-out removes it', (tester) async {
      final app = await _pumpApp(tester);
      await _writeAndLeave(tester, 'Secret plan');

      app.bridge.emit(EngineSessionEvent.rotated(sampleSession()));
      await tester.pump();
      app.bridge.emit(const EngineSessionEvent.signedOut());
      await tester.pumpAndSettle();
      expect(find.byType(WelcomeScreen), findsOneWidget);
      expect(app.holdsText, isFalse);

      await app.login();
      await tester.pumpAndSettle();
      await _openChat(tester);
      expect(_composerText(tester), isEmpty);
    });

    testWidgets('a forced sign-out inside the chat removes it', (tester) async {
      final app = await _pumpApp(tester);
      await _openChat(tester);
      await tester.enterText(find.byType(TextField), 'Secret plan');
      await tester.pump();

      app.bridge.emit(EngineSessionEvent.rotated(sampleSession()));
      await tester.pump();
      app.bridge.emit(const EngineSessionEvent.signedOut());
      await tester.pumpAndSettle();
      expect(find.byType(WelcomeScreen), findsOneWidget);
      expect(app.holdsText, isFalse);
    });

    testWidgets('changing to another account removes it', (tester) async {
      final app = await _pumpApp(tester);
      await _writeAndLeave(tester, 'Secret plan');

      app.auth.loginResult = const StoredSession(
        userId: 'user-2',
        deviceId: 'device-2',
        sessionId: 'session-2',
        refreshToken: 'refresh-token-456',
        serverUrl: _server,
      );
      await app.login();
      await tester.pumpAndSettle();
      expect(
        app.container.read(sessionControllerProvider).identity?.userId,
        'user-2',
      );

      expect(app.holdsText, isFalse);
      await _openChat(tester);
      expect(_composerText(tester), isEmpty);
    });

    for (final (name, failure) in [
      ('succeeds', null),
      ('fails', const RelayFailure(RelayErrorCode.storage)),
    ]) {
      testWidgets('a send of the old session that $name late changes nothing', (
        tester,
      ) async {
        final app = await _pumpApp(tester);
        final gate = app.chat.sendGate = Completer<void>();
        if (failure != null) app.chat.failures['send'] = failure;
        await _openChat(tester);
        await tester.enterText(find.byType(TextField), 'Hello');
        await tester.pump();
        await tester.tap(find.byTooltip('Send'));
        await tester.pump();

        await app.session.logout();
        await app.login();
        await tester.pumpAndSettle();
        await _openChat(tester);
        expect(_composerText(tester), isEmpty);
        await tester.enterText(find.byType(TextField), 'Hello again');
        await tester.pump();
        gate.complete();
        await tester.pumpAndSettle();

        expect(_composerText(tester), 'Hello again');
        expect(find.byType(SnackBar), findsNothing);
      });
    }

    testWidgets('a renewed session of the same account keeps it', (
      tester,
    ) async {
      final app = await _pumpApp(tester);
      await _writeAndLeave(tester, 'Half a thought');

      app.bridge.emit(
        EngineSessionEvent.rotated(sampleSession(refreshToken: 'rotated-1')),
      );
      await tester.pumpAndSettle();
      expect(
        app.container.read(sessionControllerProvider).status,
        SessionStatus.signedIn,
      );
      await _openChat(tester);

      expect(_composerText(tester), 'Half a thought');
    });
  });
}
