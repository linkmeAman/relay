import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';

import 'relay_motion.dart';

/// The page transitions of `design/10` §9, used by the router (P2).
abstract final class RelayTransitions {
  /// Horizontal travel of the shared-axis transition, in dp.
  static const double sharedAxisOffset = 30;

  /// Share of `RelayMotion.medium` during which the outgoing page of a fade
  /// through fades out.
  static const double fadeThroughSplit = 0.35;

  /// Shared axis X (auth steps, Welcome → Sign up/in): the incoming page
  /// slides in from +30 dp and fades in over `medium` with `enter`; the
  /// outgoing page slides to −30 dp and fades out over `short` with `exit`.
  /// Back plays it in reverse. Under reduced motion it is a `short` fade.
  static Widget sharedAxis(
    BuildContext context,
    Animation<double> animation,
    Animation<double> secondaryAnimation,
    Widget child,
  ) {
    if (RelayMotion.reduced(context)) return _reducedFade(animation, child);
    final outgoingShare =
        RelayMotion.short.inMicroseconds / RelayMotion.medium.inMicroseconds;
    final incoming = CurvedAnimation(
      parent: animation,
      curve: RelayMotion.enter,
      reverseCurve: RelayMotion.enter.flipped,
    );
    final outgoing = CurvedAnimation(
      parent: secondaryAnimation,
      curve: Interval(0, outgoingShare, curve: RelayMotion.exit),
    );
    return AnimatedBuilder(
      animation: Listenable.merge([incoming, outgoing]),
      child: child,
      builder: (context, child) {
        final direction = Directionality.of(context) == TextDirection.rtl
            ? -1.0
            : 1.0;
        final dx =
            (1 - incoming.value) * sharedAxisOffset -
            outgoing.value * sharedAxisOffset;
        return Opacity(
          opacity: (incoming.value * (1 - outgoing.value)).clamp(0.0, 1.0),
          child: Transform.translate(
            offset: Offset(dx * direction, 0),
            child: child,
          ),
        );
      },
    );
  }

  /// Fade through (Boot → Welcome/Chats, sign-in → Chats): the outgoing page
  /// fades out over the first 35% of `medium`; the incoming page fades in
  /// and scales 0.92 → 1 over the rest. Under reduced motion it is a `short`
  /// fade.
  static Widget fadeThrough(
    BuildContext context,
    Animation<double> animation,
    Animation<double> secondaryAnimation,
    Widget child,
  ) {
    if (RelayMotion.reduced(context)) return _reducedFade(animation, child);
    final incoming = CurvedAnimation(
      parent: animation,
      curve: const Interval(fadeThroughSplit, 1, curve: RelayMotion.standard),
    );
    final outgoing = CurvedAnimation(
      parent: secondaryAnimation,
      curve: const Interval(0, fadeThroughSplit, curve: RelayMotion.standard),
    );
    return AnimatedBuilder(
      animation: Listenable.merge([incoming, outgoing]),
      child: child,
      builder: (context, child) => Opacity(
        opacity: (incoming.value * (1 - outgoing.value)).clamp(0.0, 1.0),
        child: Transform.scale(
          scale: 0.92 + 0.08 * incoming.value,
          child: child,
        ),
      ),
    );
  }

  static Widget _reducedFade(Animation<double> animation, Widget child) {
    final share =
        RelayMotion.short.inMicroseconds / RelayMotion.medium.inMicroseconds;
    return FadeTransition(
      opacity: CurvedAnimation(
        parent: animation,
        curve: Interval(0, share),
        reverseCurve: Interval(1 - share, 1),
      ),
      child: child,
    );
  }
}

/// A `go_router` page with the shared-axis X transition.
class RelaySharedAxisPage<T> extends CustomTransitionPage<T> {
  const RelaySharedAxisPage({
    required super.child,
    super.key,
    super.name,
    super.arguments,
    super.restorationId,
  }) : super(
         transitionDuration: RelayMotion.medium,
         reverseTransitionDuration: RelayMotion.medium,
         transitionsBuilder: RelayTransitions.sharedAxis,
       );
}

/// A `go_router` page with the fade-through transition.
class RelayFadeThroughPage<T> extends CustomTransitionPage<T> {
  const RelayFadeThroughPage({
    required super.child,
    super.key,
    super.name,
    super.arguments,
    super.restorationId,
  }) : super(
         transitionDuration: RelayMotion.medium,
         reverseTransitionDuration: RelayMotion.medium,
         transitionsBuilder: RelayTransitions.fadeThrough,
       );
}

/// The shared-axis transition as a [PageTransitionsBuilder], for routes that
/// are not built by the router.
class RelaySharedAxisTransitionsBuilder extends PageTransitionsBuilder {
  const RelaySharedAxisTransitionsBuilder();

  @override
  Widget buildTransitions<T>(
    PageRoute<T> route,
    BuildContext context,
    Animation<double> animation,
    Animation<double> secondaryAnimation,
    Widget child,
  ) {
    return RelayTransitions.sharedAxis(
      context,
      animation,
      secondaryAnimation,
      child,
    );
  }
}
