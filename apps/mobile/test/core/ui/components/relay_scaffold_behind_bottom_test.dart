import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:relay/core/ui/components/relay_button.dart';
import 'package:relay/core/ui/components/relay_scaffold.dart';

import 'harness.dart';

const _bar = 88.0;
const _last = ValueKey('last');

/// A page behind an extended bottom bar, as the floating bar shows it.
Widget _shell(RelayScaffold page, {TextScaler textScaler = doubleText}) =>
    appHarness(
      Builder(
        builder: (context) => Scaffold(
          extendBody: true,
          bottomNavigationBar: MediaQuery.viewInsetsOf(context).bottom == 0
              ? const SafeArea(child: SizedBox(height: _bar))
              : null,
          body: page,
        ),
      ),
      textScaler: textScaler,
    );

RelayScaffold _page({
  bool behind = true,
  Widget? bottomBar,
  double height = 1200,
}) => RelayScaffold(
  scrollBehindBottom: behind,
  bottomBar: bottomBar,
  child: Column(
    crossAxisAlignment: CrossAxisAlignment.stretch,
    children: [
      SizedBox(height: height),
      const SizedBox(key: _last, height: 48),
    ],
  ),
);

void main() {
  Future<Rect> scrolledToEnd(WidgetTester tester) async {
    final scroll = tester
        .state<ScrollableState>(find.byType(Scrollable).first)
        .position;
    scroll.jumpTo(scroll.maxScrollExtent);
    await tester.pumpAndSettle();
    return tester.getRect(find.byKey(_last));
  }

  for (final height in [800.0, 300.0]) {
    testWidgets('at $height content scrolls behind the bar and clear of it', (
      tester,
    ) async {
      usePhone(tester, size: Size(360, height));
      tester.view.padding = const FakeViewPadding(top: 24, bottom: 24);
      tester.view.viewPadding = const FakeViewPadding(top: 24, bottom: 24);
      await tester.pumpWidget(_shell(_page()));
      await tester.pumpAndSettle();
      expect(
        tester.getRect(find.byType(SingleChildScrollView)).bottom,
        height,
        reason: 'the page reaches behind the bar',
      );
      final last = await scrolledToEnd(tester);
      expect(last.bottom, lessThanOrEqualTo(height - 24 - _bar));
      expect(tester.takeException(), isNull);
    });
  }

  testWidgets('the keyboard takes the place of the bar', (tester) async {
    usePhone(tester);
    tester.view.padding = const FakeViewPadding(top: 24);
    tester.view.viewPadding = const FakeViewPadding(top: 24, bottom: 24);
    tester.view.viewInsets = const FakeViewPadding(bottom: 300);
    await tester.pumpWidget(_shell(_page()));
    await tester.pumpAndSettle();
    expect(tester.getRect(find.byType(SingleChildScrollView)).bottom, 500);
    expect((await scrolledToEnd(tester)).bottom, lessThanOrEqualTo(500));
    expect(tester.takeException(), isNull);
  });

  for (final height in [800.0, 300.0, 200.0]) {
    testWidgets('at $height an own bottom button stays above the bar', (
      tester,
    ) async {
      usePhone(tester, size: Size(360, height));
      await tester.pumpWidget(
        _shell(
          _page(
            bottomBar: const RelayButton(label: 'Continue', onPressed: noop),
          ),
          textScaler: TextScaler.noScaling,
        ),
      );
      await tester.pumpAndSettle();
      await tester.ensureVisible(find.byType(RelayButton));
      await tester.pumpAndSettle();
      expect(
        tester.getRect(find.byType(RelayButton)).bottom,
        lessThanOrEqualTo(height - _bar),
      );
      expect(tester.takeException(), isNull);
    });
  }

  testWidgets('without a bar it is the page of before', (tester) async {
    usePhone(tester);
    tester.view.padding = const FakeViewPadding(top: 24, bottom: 24);
    tester.view.viewPadding = const FakeViewPadding(top: 24, bottom: 24);
    final sizes = <Rect>[];
    for (final behind in [true, false]) {
      await tester.pumpWidget(appHarness(_page(behind: behind)));
      await tester.pumpAndSettle();
      sizes
        ..add(tester.getRect(find.byType(SingleChildScrollView)))
        ..add(await scrolledToEnd(tester));
      await tester.pumpWidget(const SizedBox());
    }
    expect(sizes.sublist(0, 2), sizes.sublist(2));
    expect(sizes.first.bottom, 800 - 24);
  });
}
