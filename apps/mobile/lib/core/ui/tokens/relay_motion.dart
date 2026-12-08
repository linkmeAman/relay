import 'package:material_ui/material_ui.dart';

/// Motion durations (UID-012). Non-essential motion is removed when the user
/// has turned off animations in system settings.
abstract final class RelayMotion {
  static const Duration short = Duration(milliseconds: 150);
  static const Duration medium = Duration(milliseconds: 300);

  /// Returns [duration], or zero when reduced motion is requested.
  static Duration of(BuildContext context, Duration duration) {
    return MediaQuery.disableAnimationsOf(context) ? Duration.zero : duration;
  }
}
