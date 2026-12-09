import 'package:material_ui/material_ui.dart';

import '../../../../core/ui/motion/relay_motion.dart';
import '../../../../core/ui/motion/relay_transitions.dart';

/// Swaps sign-up steps with the shared-axis X motion (`design/10` §9): the
/// new step slides in from +30 dp and fades in, the old one slides out the
/// other way; [forward] false plays it in reverse. Under reduced motion it
/// is a short fade (UID-012).
class StepSwitcher extends StatelessWidget {
  const StepSwitcher({
    super.key,
    required this.stepKey,
    required this.forward,
    required this.child,
  });

  /// Identifies the current step; a new key starts a transition.
  final Key stepKey;
  final bool forward;
  final Widget child;

  @override
  Widget build(BuildContext context) {
    final reduced = RelayMotion.reduced(context);
    return AnimatedSwitcher(
      duration: RelayMotion.of(context, RelayMotion.medium, fade: true),
      switchInCurve: RelayMotion.enter,
      switchOutCurve: RelayMotion.exit,
      layoutBuilder: (current, previous) => Stack(
        alignment: AlignmentDirectional.topStart,
        children: [...previous, ?current],
      ),
      transitionBuilder: (child, animation) {
        if (reduced) return FadeTransition(opacity: animation, child: child);
        final incoming = child.key == stepKey;
        final sign = (incoming ? 1.0 : -1.0) * (forward ? 1.0 : -1.0);
        return FadeTransition(
          opacity: animation,
          child: AnimatedBuilder(
            animation: animation,
            child: child,
            builder: (context, child) => Transform.translate(
              offset: Offset(
                sign *
                    (1 - animation.value) *
                    RelayTransitions.sharedAxisOffset,
                0,
              ),
              child: child,
            ),
          ),
        );
      },
      child: KeyedSubtree(key: stepKey, child: child),
    );
  }
}
