import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:relay/core/ui/motion/relay_enter.dart';
import 'package:relay/core/ui/motion/relay_motion.dart';
import 'package:relay/core/ui/motion/relay_transitions.dart';

import '../components/harness.dart';

void main() {
  for (final transition in [
    RelayTransitions.sharedAxis,
    RelayTransitions.fadeThrough,
  ]) {
    testWidgets('reduced $transition fades as soon as back starts', (
      tester,
    ) async {
      final controller = AnimationController(
        vsync: tester,
        duration: RelayMotion.medium,
        value: 1,
      );
      await tester.pumpWidget(
        harness(
          Builder(
            builder: (context) => transition(
              context,
              controller,
              const AlwaysStoppedAnimation(0),
              const SizedBox(key: ValueKey('page')),
            ),
          ),
          reduceMotion: true,
        ),
      );
      controller.reverse();
      await tester.pump();
      await tester.pump(const Duration(milliseconds: 75));
      final fade = tester.widget<FadeTransition>(
        find
            .ancestor(
              of: find.byKey(const ValueKey('page')),
              matching: find.byType(FadeTransition),
            )
            .first,
      );
      expect(fade.opacity.value, closeTo(0.5, 0.01));
      await tester.pump(const Duration(milliseconds: 75));
      expect(fade.opacity.value, 0);
      controller.dispose();
    });
  }
  testWidgets('enter stops immediately when reduced motion becomes active', (
    tester,
  ) async {
    Widget app(bool reduced) => harness(
      const RelayEnter(child: Text('Message')),
      reduceMotion: reduced,
    );
    await tester.pumpWidget(app(false));
    await tester.pump(const Duration(milliseconds: 30));
    final opacity = find.descendant(
      of: find.byType(RelayEnter),
      matching: find.byType(Opacity),
    );
    expect(tester.widget<Opacity>(opacity).opacity, lessThan(1));
    await tester.pumpWidget(app(true));
    expect(tester.widget<Opacity>(opacity).opacity, 1);
    expect(tester.hasRunningAnimations, isFalse);
  });
}
