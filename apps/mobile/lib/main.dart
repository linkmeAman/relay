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
import 'services/mail_app/mail_app_launcher.dart';
import 'services/secure_storage/secure_key_value_store.dart';
import 'services/secure_storage/session_store.dart';

/// Initializes startup and provider overrides, with retry on failure
/// (UIA-001, UIA-025, ADR-033).
Future<void> main() async {
  WidgetsFlutterBinding.ensureInitialized();
  RelayFontLicenses.register();
  final isIos = defaultTargetPlatform == TargetPlatform.iOS;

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

  // The ProviderScope is built by appBuilder once startup succeeds; the gate
  // and the error screen use no providers.
  // ignore: riverpod_lint/missing_provider_scope
  runApp(
    StartupGate(
      bootstrap: start,
      appBuilder: (services) {
        final scope = services.app(const RelayApp());
        return ProviderScope(
          overrides: [
            ...scope.overrides,
            mailAppLauncherProvider.overrideWithValue(
              MethodChannelMailAppLauncher(),
            ),
          ],
          child: scope.child,
        );
      },
    ),
  );
}
