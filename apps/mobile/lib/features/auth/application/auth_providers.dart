import 'package:flutter_riverpod/flutter_riverpod.dart';

import '../../../services/mail_app/mail_app_launcher.dart';
import 'session_controller.dart';

/// The saved server address the auth screens show and name in errors.
/// Invalidate it after the Server sheet saves.
final savedServerUrlProvider = FutureProvider.autoDispose<String>(
  (ref) => ref.read(sessionControllerProvider.notifier).savedServerUrl(),
);

/// Whether an email app can be opened (`design/13` §4.4).
final mailAppAvailableProvider = FutureProvider.autoDispose<bool>(
  (ref) => ref.watch(mailAppLauncherProvider).isAvailable(),
);

/// Opens the email app; false when nothing opened.
final openMailAppProvider = Provider.autoDispose<Future<bool> Function()>(
  (ref) => ref.watch(mailAppLauncherProvider).open,
);
