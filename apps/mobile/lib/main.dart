import 'package:flutter/foundation.dart';
import 'package:intl/date_symbol_data_local.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:material_ui/material_ui.dart';

import 'app/app.dart';
import 'app/frb_engine_bridge.dart';
import 'features/settings/data/account_repository.dart';
import 'features/settings/data/bridge_account_repository.dart';
import 'features/auth/data/auth_repository.dart';
import 'features/auth/data/bridge_auth_repository.dart';
import 'features/chat/data/bridge_chat_repository.dart';
import 'features/chat/data/chat_repository.dart';
import 'services/engine/engine_service.dart';
import 'services/secure_storage/database_key_store.dart';
import 'services/secure_storage/secure_key_value_store.dart';
import 'services/secure_storage/session_store.dart';

/// Bootstrap only (UIA-001, UIA-025): initialize the Rust engine and bind
/// bridge-backed repositories via `ProviderScope` overrides.
Future<void> main() async {
  WidgetsFlutterBinding.ensureInitialized();
  await initializeDateFormatting();
  final sessionStore = SecureSessionStore(FlutterSecureKeyValueStore());
  final isIos = defaultTargetPlatform == TargetPlatform.iOS;
  final engineService = EngineService(
    bridge: const FrbEngineBridge(),
    sessionStore: sessionStore,
    platform: isIos ? 'ios' : 'android',
    deviceName: isIos ? 'Relay iOS' : 'Relay Android',
  );
  await engineService.ensureStarted();

  runApp(
    ProviderScope(
      overrides: [
        sessionStoreProvider.overrideWithValue(sessionStore),
        engineServiceProvider.overrideWithValue(engineService),
        authRepositoryProvider.overrideWithValue(
          BridgeAuthRepository(engineService: engineService),
        ),
        accountRepositoryProvider.overrideWithValue(
          const BridgeAccountRepository(),
        ),
        chatRepositoryProvider.overrideWith(
          (ref) => BridgeChatRepository(
            keyStore: ref.watch(databaseKeyStoreProvider),
          ),
        ),
      ],
      child: const RelayApp(),
    ),
  );
}
