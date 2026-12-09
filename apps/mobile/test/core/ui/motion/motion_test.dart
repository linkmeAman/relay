import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:relay/core/ui/motion/relay_enter.dart';
import 'package:relay/core/ui/motion/relay_motion.dart';
import 'package:relay/core/ui/motion/relay_shake.dart';

import '../components/harness.dart';

/// Pumps a probe and returns its context, under the given MediaQuery flags.
Future<BuildContext> _context(
  WidgetTester tester, {
  bool disableAnimations = false,
  bool accessibleNavigation = false,
}) async {
  late BuildContext captured;
  await tester.pumpWidget(
    MediaQuery(
      data: MediaQueryData(
        disableAnimations: disableAnimations,
        accessibleNavigation: accessibleNavigation,
      ),
      child: Builder(
        builder: (context) {
          captured = context;
          return const SizedBox();
        },
      ),
    ),
  );
  return captured;
}

double _dx(WidgetTester tester, Type type) => tester
    .widget<Transform>(
      find.descendant(of: find.byType(type), matching: find.byType(Transform)),
    )
    .transform
    .getTranslation()
    .x;

double _dy(WidgetTester tester, Type type) => tester
    .widget<Transform>(
      find.descendant(of: find.byType(type), matching: find.byType(Transform)),
    )
    .transform
    .getTranslation()
    .y;

void main() {
  group('RelayMotion', () {
    test('duration and easing tokens match design/10 §9', () {
      expect(RelayMotion.instant, Duration.zero);
      expect(RelayMotion.short, const Duration(milliseconds: 150));
      expect(RelayMotion.medium, const Duration(milliseconds: 300));
      expect(RelayMotion.long, const Duration(milliseconds: 450));
      expect(RelayMotion.hero, const Duration(milliseconds: 900));
      expect(RelayMotion.standard, const Cubic(0.2, 0, 0, 1));
      expect(RelayMotion.enter, const Cubic(0.05, 0.7, 0.1, 1));
      expect(RelayMotion.exit, const Cubic(0.3, 0, 0.8, 0.15));
    });

    testWidgets('reduced is false by default', (tester) async {
      expect(RelayMotion.reduced(await _context(tester)), isFalse);
    });

    testWidgets('reduced follows disableAnimations', (tester) async {
      final context = await _context(tester, disableAnimations: true);
      expect(RelayMotion.reduced(context), isTrue);
    });

    testWidgets('reduced follows accessibleNavigation', (tester) async {
      final context = await _context(tester, accessibleNavigation: true);
      expect(RelayMotion.reduced(context), isTrue);
    });

    testWidgets('reduced follows the platform reduce-motion setting', (
      tester,
    ) async {
      tester.platformDispatcher.accessibilityFeaturesTestValue =
          const FakeAccessibilityFeatures(reduceMotion: true);
      addTearDown(
        tester.platformDispatcher.clearAccessibilityFeaturesTestValue,
      );
      await tester.pumpWidget(
        Builder(
          builder: (context) {
            expect(RelayMotion.reduced(context), isTrue);
            return const SizedBox();
          },
        ),
      );
    });

    testWidgets('of keeps the duration when motion is on', (tester) async {
      final context = await _context(tester);
      expect(RelayMotion.of(context, RelayMotion.medium), RelayMotion.medium);
      expect(
        RelayMotion.of(context, RelayMotion.medium, fade: true),
        RelayMotion.medium,
      );
    });

    testWidgets('of is zero, or at most short for fades, when reduced', (
      tester,
    ) async {
      final context = await _context(tester, disableAnimations: true);
      expect(RelayMotion.of(context, RelayMotion.medium), Duration.zero);
      expect(RelayMotion.of(context, RelayMotion.hero), Duration.zero);
      expect(
        RelayMotion.of(context, RelayMotion.medium, fade: true),
        RelayMotion.short,
      );
      expect(
        RelayMotion.of(context, const Duration(milliseconds: 100), fade: true),
        const Duration(milliseconds: 100),
      );
    });
  });

  group('RelayShake', () {
    Future<GlobalKey<RelayShakeState>> pumpShake(
      WidgetTester tester, {
      bool reduceMotion = false,
    }) async {
      final key = GlobalKey<RelayShakeState>();
      await tester.pumpWidget(
        harness(
          reduceMotion: reduceMotion,
          Center(
            child: RelayShake(
              key: key,
              child: const SizedBox(width: 100, height: 56),
            ),
          ),
        ),
      );
      return key;
    }

    testWidgets('rests in place', (tester) async {
      final key = await pumpShake(tester);
      expect(_dx(tester, RelayShake), 0);
      expect(key.currentState!.isShaking, isFalse);
    });

    testWidgets('shake() plays 3 oscillations of up to 8 dp over medium', (
      tester,
    ) async {
      final key = await pumpShake(tester);
      key.currentState!.shake();
      await tester.pump();
      expect(key.currentState!.isShaking, isTrue);

      final samples = <double>[];
      for (var t = 0; t < 300; t += 5) {
        await tester.pump(const Duration(milliseconds: 5));
        samples.add(_dx(tester, RelayShake));
      }
      final peak = samples
          .map((dx) => dx.abs())
          .reduce((a, b) => a > b ? a : b);
      expect(peak, greaterThan(4));
      expect(peak, lessThanOrEqualTo(8));

      var crossings = 0;
      double? previous;
      for (final dx in samples.where((dx) => dx.abs() > 0.5)) {
        if (previous != null && dx.sign != previous.sign) crossings += 1;
        previous = dx;
      }
      expect(crossings, 5, reason: 'six half-swings are three oscillations');

      await tester.pump(const Duration(milliseconds: 20));
      expect(key.currentState!.isShaking, isFalse);
      expect(_dx(tester, RelayShake), 0);
    });

    testWidgets('does not move under reduced motion (UID-012)', (tester) async {
      final key = await pumpShake(tester, reduceMotion: true);
      key.currentState!.shake();
      await tester.pump();
      expect(key.currentState!.isShaking, isFalse);
      expect(tester.hasRunningAnimations, isFalse);
      await tester.pump(const Duration(milliseconds: 100));
      expect(_dx(tester, RelayShake), 0);
    });
  });

  group('RelayEnter', () {
    double opacity(WidgetTester tester) => tester
        .widget<Opacity>(
          find.descendant(
            of: find.byType(RelayEnter),
            matching: find.byType(Opacity),
          ),
        )
        .opacity;

    Widget enter({bool animate = true, bool reduceMotion = false}) {
      return harness(
        reduceMotion: reduceMotion,
        RelayEnter(animate: animate, child: const Text('Hi')),
      );
    }

    testWidgets('rises 8 dp and fades in over short', (tester) async {
      await tester.pumpWidget(enter());
      expect(opacity(tester), 0);
      expect(_dy(tester, RelayEnter), 8);

      await tester.pump(const Duration(milliseconds: 50));
      expect(opacity(tester), inExclusiveRange(0, 1));
      expect(_dy(tester, RelayEnter), inExclusiveRange(0, 8));

      await tester.pump(const Duration(milliseconds: 100));
      expect(opacity(tester), 1);
      expect(_dy(tester, RelayEnter), 0);
      // The ticker starts a hair after the first frame, so it completes on
      // the next tick after 150 ms.
      await tester.pump(const Duration(milliseconds: 1));
      expect(tester.hasRunningAnimations, isFalse);
    });

    testWidgets('plays only once', (tester) async {
      await tester.pumpWidget(enter());
      await tester.pumpAndSettle();
      await tester.pumpWidget(enter());
      expect(opacity(tester), 1);
      expect(tester.hasRunningAnimations, isFalse);
    });

    testWidgets('items that were already there do not animate', (tester) async {
      await tester.pumpWidget(enter(animate: false));
      expect(opacity(tester), 1);
      expect(_dy(tester, RelayEnter), 0);
      expect(tester.hasRunningAnimations, isFalse);
    });

    testWidgets('is instant under reduced motion (UID-012)', (tester) async {
      await tester.pumpWidget(enter(reduceMotion: true));
      expect(opacity(tester), 1);
      expect(_dy(tester, RelayEnter), 0);
      expect(tester.hasRunningAnimations, isFalse);
    });

    testWidgets('its child fits at 200% text (UID-011)', (tester) async {
      usePhone(tester);
      await tester.pumpWidget(
        harness(
          textScaler: doubleText,
          const RelayEnter(
            child: Text('A sent message that is long enough to wrap twice'),
          ),
        ),
      );
      await tester.pumpAndSettle();
      expect(tester.takeException(), isNull);
    });
  });
}
