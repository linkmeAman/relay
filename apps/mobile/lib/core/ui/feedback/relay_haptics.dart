import 'package:flutter/services.dart';

/// Haptic feedback per event (`design/10` §11), a thin wrapper over
/// [HapticFeedback]. Never the only signal: every event also changes what is
/// on screen. Haptics stay on under reduced motion, since they are not motion.
abstract final class RelayHaptics {
  /// A message was sent.
  static Future<void> sent() => HapticFeedback.lightImpact();

  /// A bottom navigation destination was selected.
  static Future<void> navigation() => HapticFeedback.lightImpact();

  /// A code was verified, an account created or a password reset.
  static Future<void> success() => HapticFeedback.mediumImpact();

  /// A wrong code or a failed action.
  static Future<void> error() => HapticFeedback.heavyImpact();

  /// A long-press on a message or a row.
  static Future<void> selection() => HapticFeedback.selectionClick();
}
