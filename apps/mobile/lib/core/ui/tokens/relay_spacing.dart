import 'package:flutter/foundation.dart';

/// Spacing scale (UID-004): only these values are used for layout gaps and
/// padding. Larger gaps stack tokens through [gap], never a new number.
abstract final class RelaySpacing {
  static const double xs = 4;
  static const double sm = 8;
  static const double md = 12;
  static const double lg = 16;
  static const double xl = 24;
  static const double xxl = 32;

  /// Floating navigation internal inset.
  static const double navigationInset = 6;

  /// Floating navigation item horizontal inset.
  static const double navigationItemInset = 2;

  /// The fixed scale, smallest first.
  static const List<double> scale = [xs, sm, md, lg, xl, xxl];

  /// Minimum interactive tap target (UID-008); not part of the spacing scale.
  /// Prefer `RelaySize.touch`.
  static const double touchTarget = 48;

  /// The sum of stacked scale tokens, e.g. `gap([xxl, lg])` is 48. Every
  /// part must be a token from [scale] (asserted in debug builds).
  static double gap(List<double> tokens) {
    assert(tokens.isNotEmpty, 'gap needs at least one token');
    assert(
      tokens.every(scale.contains),
      'gap takes only RelaySpacing tokens, got $tokens',
    );
    return tokens.fold(0, (sum, token) => sum + token);
  }

  @visibleForTesting
  static bool isToken(double value) => scale.contains(value);
}
