import 'package:flutter/foundation.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:intl/date_symbol_data_local.dart';
import 'package:material_ui/material_ui.dart';

import 'app/app.dart';
import 'app/bootstrap.dart';
import 'app/frb_engine_bridge.dart';
import 'app/startup_error_app.dart';
import 'core/errors/relay_failure.dart';
import 'core/ui/theme/look_controller.dart';
import 'core/ui/theme/relay_font_licenses.dart';
import 'core/ui/theme/relay_look.dart';
import 'services/reminders/reminder_alarms.dart';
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

  // RelayRoot builds the only ProviderScope once startup succeeds; the gate and
  // the error screen use no providers. Never add a second scope here to satisfy
  // the lint: it hides the services from the session (see RelayRoot).
  // ignore: riverpod_lint/missing_provider_scope
  runApp(
    RelayRoot(
      look: look,
      saveLook: lookStore.write,
      bootstrap: start,
      appUpdater: MethodChannelAppUpdater(),
      mailAppLauncher: MethodChannelMailAppLauncher(),
      reminderAlarms: reminderAlarmsFor(defaultTargetPlatform),
    ),
  );
}

/// Everything `main` runs, so a test starts the app the way the phone does
/// (UIA-001, UIA-025).
///
/// All overrides belong in this one [ProviderScope]. In a scope nested inside
/// another one, providers that declare no `dependencies` are still built in the
/// outer scope and never see the inner overrides.
class RelayRoot extends StatelessWidget {
  const RelayRoot({
    super.key,
    required this.look,
    required this.saveLook,
    required this.bootstrap,
    required this.appUpdater,
    required this.mailAppLauncher,
    this.reminderAlarms = const UnavailableReminderAlarms(),
  });

  final RelayLook look;
  final Future<void> Function(RelayLook) saveLook;
  final Future<AppServices> Function() bootstrap;
  final AppUpdater appUpdater;
  final MailAppLauncher mailAppLauncher;
  final ReminderAlarms reminderAlarms;

  @override
  Widget build(BuildContext context) => StartupGate(
    look: look,
    bootstrap: bootstrap,
    appBuilder: (services) {
      final scope = services.app(const RelayApp());
      return ProviderScope(
        overrides: [
          initialLookProvider.overrideWithValue(look),
          saveLookProvider.overrideWithValue(saveLook),
          ...scope.overrides,
          appUpdaterProvider.overrideWithValue(appUpdater),
          mailAppLauncherProvider.overrideWithValue(mailAppLauncher),
          reminderAlarmsProvider.overrideWithValue(reminderAlarms),
        ],
        child: scope.child,
      );
    },
  );
}
