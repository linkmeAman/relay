import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:relay/core/ui/brand/relay_mark.dart';

import '../components/harness.dart';

double progress(WidgetTester tester) => tester
    .widgetList<CustomPaint>(find.byType(CustomPaint))
    .map((w) => w.painter)
    .whereType<RelayMarkPainter>()
    .single
    .progress;

void main() {
  testWidgets(
    'mark handles animate updates and reduced motion during playback',
    (tester) async {
      Widget app({bool animate = false, bool reduced = false}) =>
          harness(RelayMark(size: 96, animate: animate), reduceMotion: reduced);
      await tester.pumpWidget(app());
      expect(progress(tester), 1);
      await tester.pumpWidget(app(animate: true));
      expect(progress(tester), 0);
      await tester.pump(const Duration(milliseconds: 100));
      expect(progress(tester), inExclusiveRange(0, 1));
      await tester.pumpWidget(app(animate: true, reduced: true));
      expect(progress(tester), 1);
      expect(tester.hasRunningAnimations, isFalse);
      await tester.pumpWidget(app(animate: true));
      expect(progress(tester), 1);
      expect(tester.hasRunningAnimations, isFalse);
    },
  );
  testWidgets('disabling animate completes and stops a running mark', (
    tester,
  ) async {
    await tester.pumpWidget(harness(const RelayMark(size: 96, animate: true)));
    await tester.pump(const Duration(milliseconds: 100));
    await tester.pumpWidget(harness(const RelayMark(size: 96)));
    expect(progress(tester), 1);
    expect(tester.hasRunningAnimations, isFalse);
  });

  testWidgets(
    'initially reduced-motion animate mark does not replay when motion enables',
    (tester) async {
      Widget app({required bool reduced}) => harness(
        const RelayMark(size: 96, animate: true),
        reduceMotion: reduced,
      );
      await tester.pumpWidget(app(reduced: true));
      expect(progress(tester), 1);
      expect(tester.hasRunningAnimations, isFalse);

      await tester.pumpWidget(app(reduced: false));
      expect(progress(tester), 1);
      expect(tester.hasRunningAnimations, isFalse);
    },
  );
}
