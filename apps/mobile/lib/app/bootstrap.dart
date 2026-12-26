import 'dart:async';

import 'package:flutter/widgets.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';

import '../features/auth/application/session_controller.dart';
import '../features/auth/data/auth_repository.dart';
import '../features/auth/data/bridge_auth_repository.dart';
import '../features/chat/data/bridge_chat_repository.dart';
import '../features/chat/data/bridge_contacts_repository.dart';
import '../features/chat/data/chat_repository.dart';
import '../features/chat/data/contacts_repository.dart';
import '../features/devices/data/bridge_devices_repository.dart';
import '../features/devices/data/devices_repository.dart';
import '../features/profile/data/bridge_profile_repository.dart';
import '../features/profile/data/profile_repository.dart';
import '../features/settings/data/bridge_settings_repository.dart';
import '../features/settings/data/settings_repository.dart';
import '../features/taste/application/taste_unsaved.dart';
import '../features/taste/data/bridge_taste_repository.dart';
import '../features/taste/data/taste_repository.dart';
import '../services/engine/engine_service.dart';
import '../services/secure_storage/database_key_store.dart';
import '../services/secure_storage/session_store.dart';
import 'taste_switch.dart';

/// The one chat repository of the signed-in account. The contacts share it, so
/// the engine's chat service is configured in one place (CE-020).
final _accountChatsProvider = Provider<BridgeChatRepository>((ref) {
  final account = ref.watch(
    sessionControllerProvider.select(
      (session) => (session.identity?.serverUrl, session.identity?.userId),
    ),
  );
  final repository = BridgeChatRepository(
    keyStore: ref.watch(databaseKeyStoreProvider),
    userId: account.$2,
    isCurrentAccount: () =>
        (
          ref.read(sessionControllerProvider).identity?.serverUrl,
          ref.read(sessionControllerProvider).identity?.userId,
        ) ==
        account,
  );
  ref.onDispose(repository.endAccount);
  return repository;
});

/// Every service `runApp` needs, built once at start (UIA-001, UIA-025).
class AppServices {
  const AppServices({required this.sessionStore, required this.engineService});

  final SessionStore sessionStore;
  final EngineService engineService;

  /// [child], wired to this bootstrap: the bridge-backed repositories share
  /// the one engine instance the app runs.
  ProviderScope app(Widget child) => ProviderScope(
    overrides: [
      sessionStoreProvider.overrideWithValue(sessionStore),
      engineServiceProvider.overrideWithValue(engineService),
      authRepositoryProvider.overrideWith(
        (ref) => BridgeAuthRepository(
          engineService: engineService,
          keyStore: ref.watch(databaseKeyStoreProvider),
        ),
      ),
      devicesRepositoryProvider.overrideWithValue(
        const BridgeDevicesRepository(),
      ),
      // Rebuilt per account, like the chat repository below, so You drops the
      // previous account's details and its late answers.
      profileRepositoryProvider.overrideWith((ref) {
        final account = ref.watch(
          sessionControllerProvider.select(
            (session) =>
                (session.identity?.serverUrl, session.identity?.userId),
          ),
        );
        var active = true;
        ref.onDispose(() => active = false);
        return BridgeProfileRepository(
          userId: account.$2,
          isCurrentAccount: () =>
              active &&
              (
                    ref.read(sessionControllerProvider).identity?.serverUrl,
                    ref.read(sessionControllerProvider).identity?.userId,
                  ) ==
                  account,
        );
      }),
      settingsRepositoryProvider.overrideWithValue(
        const BridgeSettingsRepository(),
      ),
      chatRepositoryProvider.overrideWith(
        (ref) => ref.watch(_accountChatsProvider),
      ),
      contactsRepositoryProvider.overrideWith(
        (ref) => BridgeContactsRepository(ref.watch(_accountChatsProvider)),
      ),
      tasteAccountProvider.overrideWith(
        (ref) => ref.watch(
          sessionControllerProvider.select(
            (session) =>
                (session.identity?.serverUrl, session.identity?.userId),
          ),
        ),
      ),
      // Rebuilt per account, too. Without the build switch there is none, and
      // the engine's Memes part is never opened.
      tasteRepositoryProvider.overrideWith((ref) {
        if (!ref.watch(tasteSwitchProvider)) {
          throw StateError('Memes is not part of this build');
        }
        return BridgeTasteRepository(ref.watch(_accountChatsProvider));
      }),
    ],
    child: child,
  );
}

/// Builds the app's services and starts the engine (UIA-001, UIA-025).
///
/// An empty, invalid or disallowed server URL leaves the engine unstarted so
/// Welcome requires the Server sheet; other failures propagate (`ADR-033`).
Future<AppServices> bootstrap({
  required SessionStore sessionStore,
  required EngineBridge bridge,
  required String platform,
  required String deviceName,
}) async {
  final engineService = EngineService(
    bridge: bridge,
    sessionStore: sessionStore,
    platform: platform,
    deviceName: deviceName,
  );
  try {
    await engineService.ensureStarted();
  } on Object {
    unawaited(engineService.dispose());
    rethrow;
  }
  return AppServices(sessionStore: sessionStore, engineService: engineService);
}
