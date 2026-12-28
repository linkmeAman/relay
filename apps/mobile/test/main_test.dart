import 'dart:async';

import 'package:flutter/services.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_secure_storage/flutter_secure_storage.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:relay/app/app.dart';
import 'package:relay/app/bootstrap.dart';
import 'package:relay/bridge/generated/api/account.dart' as bridge_account;
import 'package:relay/bridge/generated/api/chat.dart' as bridge_chat;
import 'package:relay/bridge/generated/frb_generated.dart';
import 'package:relay/core/ui/theme/look_controller.dart';
import 'package:relay/core/ui/theme/relay_look.dart';
import 'package:relay/features/auth/application/auth_providers.dart';
import 'package:relay/features/auth/presentation/screens/sign_in_screen.dart';
import 'package:relay/features/chat/presentation/screens/chats_screen.dart';
import 'package:relay/main.dart';
import 'package:relay/services/mail_app/mail_app_launcher.dart';
import 'package:relay/services/updates/app_updater.dart';

import 'services/engine/engine_service_test.dart';
import 'support/fake_rust_lib_api.dart';
import 'support/fakes.dart';

/// The engine below the bridge, with an account and no chats.
class _Engine extends FakeRustLibApi {
  final changes = StreamController<bridge_chat.ChatChangeEvent>.broadcast();
  final states = StreamController<bridge_chat.ChatSyncState>.broadcast();

  @override
  Future<void> crateApiChatChatConfigure({
    required String dataDir,
    required List<int> dbKey,
  }) async {}

  @override
  Future<List<bridge_chat.ChatSummary>> crateApiChatChatConversations() async =>
      const [];

  @override
  Future<void> crateApiChatChatRefreshConversations() async {}

  @override
  Stream<bridge_chat.ChatChangeEvent> crateApiChatChatChangesStream() =>
      changes.stream;

  @override
  Stream<bridge_chat.ChatSyncState> crateApiChatChatStateStream() =>
      states.stream;
}

const _server = 'http://127.0.0.1:8080';

/// Starts the app exactly as `main` does; only the platform is replaced.
Future<void> _start(
  WidgetTester tester,
  FakeRustLibApi api,
  FakeSessionStore store, {
  RelayLook look = RelayLook.fresh,
  Future<void> Function(RelayLook)? saveLook,
  AppUpdater appUpdater = const UnavailableAppUpdater(),
  MailAppLauncher mailAppLauncher = const UnavailableMailAppLauncher(),
}) async {
  FlutterSecureStorage.setMockInitialValues({});
  tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(
    const MethodChannel('plugins.flutter.io/path_provider'),
    (_) async => '/tmp/relay-root-test',
  );
  RustLib.initMock(api: api);
  addTearDown(RustLib.dispose);
  late AppServices services;
  addTearDown(() => services.engineService.dispose());
  await tester.pumpWidget(
    RelayRoot(
      look: look,
      saveLook: saveLook ?? (_) async {},
      bootstrap: () async => services = await bootstrap(
        sessionStore: store,
        bridge: FakeEngineBridge(),
        platform: 'android',
        deviceName: 'Relay Android',
      ),
      appUpdater: appUpdater,
      mailAppLauncher: mailAppLauncher,
    ),
  );
  await tester.pumpAndSettle();
}

void main() {
  testWidgets('the started app signs in through its own screens', (
    tester,
  ) async {
    final logins = <String>[];
    final api = _Engine()
      ..onLogin = ({required handle, required password}) async {
        logins.add('$handle $password');
        return const bridge_account.StoredSession(
          userId: 'user-1',
          deviceId: 'device-1',
          sessionId: 'session-1',
          refreshToken: 'fixture',
        );
      };
    final store = FakeSessionStore()..serverUrl = _server;
    await _start(tester, api, store);

    await tester.tap(find.text('I already have an account'));
    await tester.pumpAndSettle();
    final fields = find.descendant(
      of: find.byType(SignInScreen),
      matching: find.byType(TextField),
    );
    await tester.enterText(fields.at(0), 'alice');
    await tester.enterText(fields.at(1), 'fixture-password');
    await tester.tap(
      find.descendant(
        of: find.byType(SignInScreen),
        matching: find.widgetWithText(FilledButton, 'Sign in'),
      ),
    );
    await tester.pumpAndSettle();

    expect(logins, ['alice fixture-password']);
    expect(find.byType(ChatsScreen), findsOneWidget);
    expect(store.session?.identity.userId, 'user-1');
  });

  testWidgets('the started app restores a saved session', (tester) async {
    var restores = 0;
    final api = _Engine()
      ..onRestore = ({required stored}) async {
        restores += 1;
        return stored;
      };
    await _start(
      tester,
      api,
      FakeSessionStore()
        ..serverUrl = _server
        ..session = sampleSession(),
    );

    expect(restores, 1);
    expect(find.byType(ChatsScreen), findsOneWidget);
  });

  testWidgets('the look and the platform services reach the whole app', (
    tester,
  ) async {
    final saved = <RelayLook>[];
    final updater = _Updater();
    final mail = _MailApp();
    await _start(
      tester,
      _Engine(),
      FakeSessionStore()..serverUrl = _server,
      look: RelayLook.pop,
      saveLook: (look) async => saved.add(look),
      appUpdater: updater,
      mailAppLauncher: mail,
    );

    // Nested scopes hide the inner overrides from providers built outside.
    expect(find.byType(ProviderScope), findsOneWidget);
    final container = ProviderScope.containerOf(
      tester.element(find.byType(RelayApp)),
    );
    expect(container.read(lookControllerProvider).look, RelayLook.pop);
    expect(container.read(appUpdaterProvider), same(updater));
    // Through a dependent provider, as the pages use it.
    expect(await container.read(openMailAppProvider)(), isTrue);
    expect(mail.opened, 1);

    container.read(lookControllerProvider.notifier).select(RelayLook.fresh);
    await tester.pumpAndSettle();
    expect(saved, [RelayLook.fresh]);
  });
}

class _MailApp extends UnavailableMailAppLauncher {
  int opened = 0;

  @override
  Future<bool> open() async {
    opened += 1;
    return true;
  }
}

class _Updater extends UnavailableAppUpdater {}
