import 'package:flutter/foundation.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:intl/date_symbol_data_local.dart';
import 'package:material_ui/material_ui.dart';

import 'app/app.dart';
import 'app/bootstrap.dart';
import 'app/frb_engine_bridge.dart';
import 'core/ui/theme/relay_font_licenses.dart';
import 'services/mail_app/mail_app_launcher.dart';
import 'services/secure_storage/secure_key_value_store.dart';
import 'services/secure_storage/session_store.dart';

/// Bootstrap only (UIA-001, UIA-025): initialize the Rust engine and bind
/// bridge-backed repositories via `ProviderScope` overrides. Startup never
/// throws, even when the stored server URL is missing or refused
/// (`ADR-033` §2).
Future<void> main() async {
  WidgetsFlutterBinding.ensureInitialized();
  RelayFontLicenses.register();
  await initializeDateFormatting();
  final isIos = defaultTargetPlatform == TargetPlatform.iOS;
  final services = await bootstrap(
    sessionStore: SecureSessionStore(FlutterSecureKeyValueStore()),
    bridge: const FrbEngineBridge(),
    platform: isIos ? 'ios' : 'android',
    deviceName: isIos ? 'Relay iOS' : 'Relay Android',
  );

  final scope = services.app(const RelayApp());
  runApp(
    ProviderScope(
      overrides: [
        ...scope.overrides,
        mailAppLauncherProvider.overrideWithValue(
          MethodChannelMailAppLauncher(),
        ),
      ],
      child: scope.child,
    ),
  );
}
