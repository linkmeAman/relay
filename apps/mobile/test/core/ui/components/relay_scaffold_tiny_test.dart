import 'dart:math' as math;

import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:relay/core/ui/components/relay_button.dart';
import 'package:relay/core/ui/components/relay_scaffold.dart';

import 'harness.dart';

class _Counter extends StatefulWidget {
  const _Counter();

  @override
  State<_Counter> createState() => _CounterState();
}

class _CounterState extends State<_Counter> {
  int count = 0;

  @override
  Widget build(BuildContext context) => RelayButton(
    label: 'Continue $count',
    onPressed: () => setState(() => count++),
  );
}

void main() {
  for (final scale in [TextScaler.noScaling, doubleText]) {
    for (final height in [80.0, 143.0, 144.0, 145.0]) {
      testWidgets('footer reachable at $height and $scale', (tester) async {
        usePhone(tester, size: Size(360, height));
        final semantics = tester.ensureSemantics();
        await tester.pumpWidget(
          appHarness(
            const RelayScaffold(
              showAppBar: false,
              bottomBar: _Counter(),
              child: SizedBox(key: ValueKey('form'), height: 200),
            ),
            textScaler: scale,
          ),
        );
        if (height >= 144) {
          expect(tester.getTopLeft(find.byKey(const ValueKey('form'))).dy, 16);
          // The pinned area is as before: at most half the page. A button
          // that large text makes taller scrolls inside it.
          final bar = tester.getRect(
            find.ancestor(
              of: find.byType(RelayButton),
              matching: find.byType(SingleChildScrollView),
            ),
          );
          final button = tester.getSize(find.byType(RelayButton)).height;
          expect(bar.bottom, height);
          expect(bar.height, math.min(height / 2, 8 + button + 16));
          expect(tester.getTopLeft(find.byType(RelayButton)).dy, bar.top + 8);
        }
        await tester.ensureVisible(find.byType(RelayButton));
        await tester.pumpAndSettle();
        final rect = tester.getRect(find.byType(RelayButton));
        if (height >= 144 && scale == doubleText) {
          // The pinned area is lower than this button, but shows more than a
          // touch target of it (UID-008).
          final shown = rect.intersect(
            Rect.fromLTRB(0, height / 2, 360, height),
          );
          expect(shown.height, greaterThanOrEqualTo(48));
        } else {
          expect(rect.height, greaterThanOrEqualTo(48));
          expect(rect.top, greaterThanOrEqualTo(0));
          expect(rect.bottom, lessThanOrEqualTo(height));
        }
        expect(find.byType(RelayButton), findsOneWidget);
        expect(find.bySemanticsLabel('Continue 0'), findsOneWidget);
        await tester.tap(find.byType(RelayButton));
        await tester.pump();
        expect(find.text('Continue 1'), findsOneWidget);
        expect(tester.takeException(), isNull);
        semantics.dispose();
      });
    }
  }

  testWidgets('resize and keyboard preserve form focus and footer state', (
    tester,
  ) async {
    usePhone(tester, size: const Size(360, 180));
    final semantics = tester.ensureSemantics();
    final focus = FocusNode();
    addTearDown(focus.dispose);
    await tester.pumpWidget(
      appHarness(
        RelayScaffold(
          showAppBar: false,
          bottomBar: const _Counter(),
          child: TextField(focusNode: focus),
        ),
      ),
    );
    await tester.tap(find.byType(RelayButton));
    await tester.pump();
    await tester.enterText(find.byType(TextField), 'typed');
    expect(focus.hasPrimaryFocus, isTrue);
    for (final height in [120.0, 180.0, 120.0]) {
      tester.view.physicalSize = Size(360, height);
      await tester.pump();
      expect(focus.hasPrimaryFocus, isTrue);
      expect(find.text('typed'), findsOneWidget);
      expect(find.text('Continue 1'), findsOneWidget);
      expect(find.byType(RelayButton), findsOneWidget);
    }
    tester.view.viewInsets = const FakeViewPadding(bottom: 40);
    await tester.pump();
    expect(focus.hasPrimaryFocus, isTrue);
    expect(find.text('typed'), findsOneWidget);
    expect(find.text('Continue 1'), findsOneWidget);
    expect(find.byType(RelayButton), findsOneWidget);
    tester.view.viewInsets = const FakeViewPadding();
    await tester.pump();
    expect(focus.hasPrimaryFocus, isTrue);
    expect(find.text('typed'), findsOneWidget);
    expect(find.text('Continue 1'), findsOneWidget);
    focus.nextFocus();
    await tester.pump();
    expect(focus.hasPrimaryFocus, isFalse);
    expect(
      FocusManager.instance.primaryFocus?.context
          ?.findAncestorWidgetOfExactType<RelayButton>(),
      isNotNull,
    );
    expect(find.bySemanticsLabel('Continue 1'), findsOneWidget);
    expect(tester.takeException(), isNull);
    semantics.dispose();
  });

  testWidgets('non-scrolling pages keep the pinned bar', (tester) async {
    usePhone(tester, size: const Size(360, 120));
    await tester.pumpWidget(
      appHarness(
        const RelayScaffold(
          showAppBar: false,
          scroll: false,
          bottomBar: _Counter(),
          child: SizedBox(key: ValueKey('form')),
        ),
      ),
    );
    expect(tester.getSize(find.byKey(const ValueKey('form'))).height, 60);
    expect(find.byType(RelayButton), findsOneWidget);
    expect(tester.takeException(), isNull);
  });
}
