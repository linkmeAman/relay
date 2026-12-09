import 'package:flutter/widgets.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';

import '../features/auth/data/auth_repository.dart';
import '../features/auth/data/bridge_auth_repository.dart';
import '../features/chat/data/bridge_chat_repository.dart';
import '../features/chat/data/chat_repository.dart';
import '../features/devices/data/bridge_devices_repository.dart';
import '../features/devices/data/devices_repository.dart';
import '../features/profile/data/bridge_profile_repository.dart';
import '../features/profile/data/profile_repository.dart';
import '../features/settings/data/account_repository.dart';
import '../features/settings/data/bridge_account_repository.dart';
import '../features/settings/data/bridge_settings_repository.dart';
import '../features/settings/data/settings_repository.dart';
import '../services/engine/engine_service.dart';
import '../services/secure_storage/database_key_store.dart';
import '../services/secure_storage/session_store.dart';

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
      authRepositoryProvider.overrideWithValue(
        BridgeAuthRepository(engineService: engineService),
      ),
      accountRepositoryProvider.overrideWithValue(
        const BridgeAccountRepository(),
      ),
      devicesRepositoryProvider.overrideWithValue(
        const BridgeDevicesRepository(),
      ),
      profileRepositoryProvider.overrideWithValue(
        const BridgeProfileRepository(),
      ),
      settingsRepositoryProvider.overrideWithValue(
        const BridgeSettingsRepository(),
      ),
      chatRepositoryProvider.overrideWith(
        (ref) =>
            BridgeChatRepository(keyStore: ref.watch(databaseKeyStoreProvider)),
      ),
    ],
    child: child,
  );
}

/// Builds the app's services and starts the engine (UIA-001, UIA-025).
///
/// Startup never throws out of `main`: an empty, invalid or disallowed server
/// URL leaves the engine unstarted, so the session controller reports "no
/// server" and Welcome requires the Server sheet (`ADR-033` §2).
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
  // A refused URL must not crash a fresh install; the session controller
  // reports it on restore instead (`ADR-033` §2).
  await engineService.ensureStarted().catchError((Object _) {});
  return AppServices(sessionStore: sessionStore, engineService: engineService);
}
