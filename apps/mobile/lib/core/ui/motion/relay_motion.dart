import 'package:material_ui/material_ui.dart';

/// Motion tokens and the reduced-motion switch (`design/10` §9, UID-012).
abstract final class RelayMotion {
  static const Duration instant = Duration.zero;
  static const Duration short = Duration(milliseconds: 150);
  static const Duration medium = Duration(milliseconds: 300);
  static const Duration long = Duration(milliseconds: 450);

  /// The welcome mark draw-in; plays once.
  static const Duration hero = Duration(milliseconds: 900);

  static const Curve standard = Cubic(0.2, 0, 0, 1);

  /// Emphasized decelerate.
  static const Curve enter = Cubic(0.05, 0.7, 0.1, 1);

  /// Emphasized accelerate.
  static const Curve exit = Cubic(0.3, 0, 0.8, 0.15);

  /// True when the user asked for less motion: animations disabled,
  /// accessible navigation on, or the platform's reduce-motion setting.
  static bool reduced(BuildContext context) {
    if (MediaQuery.maybeDisableAnimationsOf(context) ?? false) return true;
    if (MediaQuery.maybeAccessibleNavigationOf(context) ?? false) return true;
    final view = View.maybeOf(context);
    return view?.platformDispatcher.accessibilityFeatures.reduceMotion ?? false;
  }

  /// [duration] normally; under reduced motion zero, or at most [short] when
  /// [fade] is true (a fade is the allowed reduced transition).
  static Duration of(
    BuildContext context,
    Duration duration, {
    bool fade = false,
  }) {
    if (!reduced(context)) return duration;
    if (!fade) return Duration.zero;
    return duration < short ? duration : short;
  }
}
