import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:go_router/go_router.dart';

/// Two quick taps on [target] open [location] once: one step back returns to
/// the page before. The second round shows that it opens again after that.
Future<void> expectOnePage(
  WidgetTester tester,
  GoRouter router,
  Finder target,
  String location,
) async {
  final before = router.state.uri;
  for (var round = 0; round < 2; round += 1) {
    await Scrollable.ensureVisible(tester.element(target), alignment: 0.5);
    await tester.pumpAndSettle();
    await tester.tap(target);
    await tester.tap(target);
    await tester.pumpAndSettle();
    expect('${router.state.uri}', location);
    router.pop();
    await tester.pumpAndSettle();
    expect(router.state.uri, before);
  }
}
