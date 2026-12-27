import 'package:flutter/foundation.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:intl/date_symbol_data_local.dart';
import 'package:material_ui/material_ui.dart';

import 'app/app.dart';
import 'app/bootstrap.dart';
import 'app/frb_engine_bridge.dart';
import 'app/startup_error_app.dart';
import 'core/errors/relay_failure.dart';
import 'core/ui/theme/relay_font_licenses.dart';
import 'core/ui/theme/look_controller.dart';
import 'services/secure_storage/look_store.dart';
import 'services/mail_app/mail_app_launcher.dart';
import 'services/secure_storage/secure_key_value_store.dart';
import 'services/secure_storage/session_store.dart';
import 'services/updates/app_updater.dart';

/// Initializes startup and provider overrides, with retry on failure
/// (UIA-001, UIA-025, ADR-033).
Future<void> main() async {
  WidgetsFlutterBinding.ensureInitialized();
  RelayFontLicenses.register();
  final isIos = defaultTargetPlatform == TargetPlatform.iOS;
  final lookStore = LookStore(FlutterSecureKeyValueStore());
  final look = await lookStore.read();

  Future<AppServices> start() async {
    try {
      await initializeDateFormatting();
      return await bootstrap(
        sessionStore: SecureSessionStore(FlutterSecureKeyValueStore()),
        bridge: const FrbEngineBridge(),
        platform: isIos ? 'ios' : 'android',
        deviceName: isIos ? 'Relay iOS' : 'Relay Android',
      );
    } catch (error) {
      debugPrint(
        'Startup failed: ${error is RelayFailure ? error.code.wire : error.runtimeType}',
      );
      rethrow;
    }
  }

  runApp(
    ProviderScope(
      overrides: [
        initialLookProvider.overrideWithValue(look),
        saveLookProvider.overrideWithValue(lookStore.write),
      ],
      child: StartupGate(
        look: look,
        bootstrap: start,
        appBuilder: (services) {
          final scope = services.app(const RelayApp());
          return ProviderScope(
            overrides: [
              ...scope.overrides,
              appUpdaterProvider.overrideWithValue(MethodChannelAppUpdater()),
              mailAppLauncherProvider.overrideWithValue(
                MethodChannelMailAppLauncher(),
              ),
            ],
            child: scope.child,
          );
        },
      ),
    ),
  );
}
