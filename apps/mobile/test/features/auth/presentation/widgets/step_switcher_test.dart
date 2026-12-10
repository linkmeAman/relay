import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:relay/core/ui/motion/relay_motion.dart';
import 'package:relay/features/auth/presentation/widgets/step_switcher.dart';

Widget _step(int step, {VoidCallback? onTap, bool reduced = false}) {
  return Directionality(
    textDirection: TextDirection.ltr,
    child: MediaQuery(
      data: MediaQueryData(disableAnimations: reduced),
      child: Align(
        alignment: Alignment.topLeft,
        child: StepSwitcher(
          stepKey: ValueKey('step $step'),
          forward: true,
          child: Semantics(
            label: 'step $step',
            child: GestureDetector(
              onTap: onTap,
              behavior: HitTestBehavior.opaque,
              child: SizedBox(width: step == 1 ? 240 : 80, height: 80),
            ),
          ),
        ),
      ),
    ),
  );
}

class _Counted extends StatefulWidget {
  const _Counted(this.inits);
  final List<int> inits;
  @override
  State<_Counted> createState() => _CountedState();
}

class _CountedState extends State<_Counted> {
  @override
  void initState() {
    super.initState();
    widget.inits.add(1);
  }

  @override
  Widget build(BuildContext context) => const SizedBox(width: 10, height: 10);
}

void main() {
  testWidgets('outgoing step keeps its state during the swap', (tester) async {
    final first = <int>[];
    Widget step(int n, List<int> inits) => Directionality(
      textDirection: TextDirection.ltr,
      child: StepSwitcher(
        stepKey: ValueKey('step $n'),
        forward: true,
        child: _Counted(inits),
      ),
    );
    await tester.pumpWidget(step(1, first));
    await tester.pumpWidget(step(2, <int>[]));
    await tester.pump(const Duration(milliseconds: 50));

    // Rebuilding the outgoing step from scratch would rerun its initState
    // (autofocus, timers) and drop its field state mid-transition.
    expect(first, hasLength(1));
    await tester.pumpAndSettle();
  });

  testWidgets('outgoing step ends after short while incoming continues', (
    tester,
  ) async {
    await tester.pumpWidget(_step(1));
    await tester.pumpWidget(_step(2));
    await tester.pump();
    await tester.pump(RelayMotion.short);
    await tester.pump(const Duration(milliseconds: 1));

    expect(find.byKey(const ValueKey('step 1')), findsNothing);
    expect(find.byKey(const ValueKey('step 2')), findsOneWidget);
    expect(tester.hasRunningAnimations, isTrue);
    await tester.pumpAndSettle();
  });

  testWidgets('outgoing step ignores taps and semantics during the swap', (
    tester,
  ) async {
    final semantics = tester.ensureSemantics();
    var oldTaps = 0;
    var newTaps = 0;
    await tester.pumpWidget(_step(1, onTap: () => oldTaps++));
    await tester.pumpWidget(_step(2, onTap: () => newTaps++));
    await tester.pump(const Duration(milliseconds: 50));

    expect(find.byKey(const ValueKey('step 1')), findsOneWidget);
    await tester.tapAt(const Offset(160, 40));
    expect(oldTaps, 0);
    expect(find.semantics.byLabel('step 1'), findsNothing);
    expect(find.semantics.byLabel('step 2'), findsOne);
    await tester.tapAt(const Offset(40, 40));
    expect(newTaps, 1);
    await tester.pumpAndSettle();
    semantics.dispose();
  });

  testWidgets('reduced motion keeps both phases at most short', (tester) async {
    await tester.pumpWidget(_step(1, reduced: true));
    final switcher = tester.widget<AnimatedSwitcher>(
      find.byType(AnimatedSwitcher),
    );
    expect(switcher.duration, lessThanOrEqualTo(RelayMotion.short));
    expect(switcher.reverseDuration, lessThanOrEqualTo(RelayMotion.short));
  });
}
