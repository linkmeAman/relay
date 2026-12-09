import 'dart:math' as math;

import 'package:material_ui/material_ui.dart';

import '../tokens/relay_spacing.dart';
import 'relay_motion.dart';

/// Shakes its child sideways to signal a rejected input: 3 oscillations of
/// ±8 dp over `RelayMotion.medium` (`design/10` §9). Call [shake] through a
/// `GlobalKey<RelayShakeState>`. Under reduced motion it does not move; the
/// caller's error styling is the instant highlight (UID-012).
class RelayShake extends StatefulWidget {
  const RelayShake({super.key, required this.child});

  final Widget child;

  @override
  State<RelayShake> createState() => RelayShakeState();
}

class RelayShakeState extends State<RelayShake>
    with SingleTickerProviderStateMixin {
  late final AnimationController _controller = AnimationController(
    vsync: this,
    duration: RelayMotion.medium,
  );

  /// Whether the last [shake] call animated (false under reduced motion).
  bool get isShaking => _controller.isAnimating;

  /// Plays the shake once, or nothing under reduced motion.
  void shake() {
    if (RelayMotion.reduced(context)) return;
    _controller.forward(from: 0);
  }

  @override
  void dispose() {
    _controller.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    return AnimatedBuilder(
      animation: _controller,
      child: widget.child,
      builder: (context, child) {
        final t = _controller.value;
        final dx =
            math.sin(t * 3 * 2 * math.pi) * RelaySpacing.sm * (1 - t * 0.5);
        return Transform.translate(
          offset: Offset(_controller.isAnimating ? dx : 0, 0),
          child: child,
        );
      },
    );
  }
}
