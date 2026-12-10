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
      reverseDuration: RelayMotion.of(context, RelayMotion.short, fade: true),
      switchInCurve: RelayMotion.enter,
      switchOutCurve: RelayMotion.exit,
      layoutBuilder: (current, previous) => Stack(
        alignment: AlignmentDirectional.topStart,
        // Every child gets the same keyed wrapper, so a step keeps its state
        // when it moves from current to outgoing; only the outgoing one is
        // inert to taps, keyboard focus, and screen readers.
        children: [
          for (final child in previous) _inert(child, inert: true),
          if (current != null) _inert(current, inert: false),
        ],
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

  static Widget _inert(Widget child, {required bool inert}) => IgnorePointer(
    key: child.key,
    ignoring: inert,
    child: ExcludeFocus(
      excluding: inert,
      child: ExcludeSemantics(excluding: inert, child: child),
    ),
  );
}
