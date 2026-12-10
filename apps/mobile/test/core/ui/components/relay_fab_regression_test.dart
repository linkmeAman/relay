import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:relay/core/ui/components/relay_fab.dart';

import 'harness.dart';

void main() {
  testWidgets('FAB padding and spacing stay continuous in both directions', (
    tester,
  ) async {
    Widget app(bool extended) => harness(
      Center(
        child: RelayFab(
          label: 'New chat',
          icon: Icons.add_rounded,
          onPressed: noop,
          extended: extended,
        ),
      ),
    );
    double width() => tester.getSize(find.byType(FloatingActionButton)).width;
    await tester.pumpWidget(app(true));
    final expanded = width();
    await tester.pumpWidget(app(false));
    expect(width(), closeTo(expanded, 0.01));
    await tester.pump(const Duration(milliseconds: 75));
    expect(width(), inExclusiveRange(56, expanded));
    await tester.pumpAndSettle();
    expect(width(), 56);
    await tester.pumpWidget(app(true));
    expect(width(), closeTo(56, 0.01));
    await tester.pump(const Duration(milliseconds: 75));
    expect(width(), inExclusiveRange(56, expanded));
    await tester.pumpAndSettle();
    expect(width(), expanded);
  });
}
