import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';

/// Opens the user's email app from the code screens (`design/13` §4.4).
/// A platform adapter behind a Dart interface (UIA-036).
abstract interface class MailAppLauncher {
  /// Whether an email app can be opened; the button is hidden otherwise.
  Future<bool> isAvailable();

  /// Opens the email app; false when nothing could be opened.
  Future<bool> open();
}

/// The default: no email app. Tests and platforms without the channel use it.
class UnavailableMailAppLauncher implements MailAppLauncher {
  const UnavailableMailAppLauncher();

  @override
  Future<bool> isAvailable() async => false;

  @override
  Future<bool> open() async => false;
}

/// The method channel `relay/mail_app` (methods `isAvailable` and `open`),
/// answered by `MainActivity.kt` on Android. Every other platform, iOS
/// included, reports false in v2. A missing handler or a platform error
/// also reads as false, so the button simply stays hidden.
class MethodChannelMailAppLauncher implements MailAppLauncher {
  MethodChannelMailAppLauncher({
    this.channel = const MethodChannel(channelName),
    TargetPlatform? platform,
  }) : _platform = platform ?? defaultTargetPlatform;

  static const String channelName = 'relay/mail_app';
  static const String isAvailableMethod = 'isAvailable';
  static const String openMethod = 'open';

  final MethodChannel channel;
  final TargetPlatform _platform;

  @override
  Future<bool> isAvailable() => _call(isAvailableMethod);

  @override
  Future<bool> open() => _call(openMethod);

  Future<bool> _call(String method) async {
    if (_platform != TargetPlatform.android) return false;
    try {
      return await channel.invokeMethod<bool>(method) ?? false;
    } on PlatformException {
      return false;
    } on MissingPluginException {
      return false;
    }
  }
}

/// The launcher the app uses; `main.dart` overrides it with the method
/// channel implementation (UIA-025).
final mailAppLauncherProvider = Provider<MailAppLauncher>(
  (ref) => const UnavailableMailAppLauncher(),
);
