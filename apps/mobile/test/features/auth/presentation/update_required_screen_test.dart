import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:relay/core/ui/brand/relay_mark.dart';
import 'package:relay/features/auth/presentation/screens/update_required_screen.dart';

import '../../../support/pump.dart';

void main() {
  testWidgets('update required explains the block and offers no way out', (
    tester,
  ) async {
    await tester.pumpWidget(relayTestApp(const UpdateRequiredScreen()));
    await tester.pumpAndSettle();

    expect(find.text('Update required'), findsOneWidget);
    expect(find.byType(RelayMark), findsOneWidget);
    expect(
      find.text(
        "This version of Relay can't talk to the server any more. "
        'Install the latest version to keep chatting.',
      ),
      findsOneWidget,
    );
    expect(find.byType(FilledButton), findsNothing);
    expect(find.byType(TextButton), findsNothing);
    expect(
      find.descendant(
        of: find.byType(UpdateRequiredScreen),
        matching: find.byWidgetPredicate(
          (widget) => widget is PopScope && !widget.canPop,
        ),
      ),
      findsOneWidget,
    );
  });

  testWidgets('update required fits at 200% text', (tester) async {
    await tester.pumpWidget(
      relayTestApp(const UpdateRequiredScreen(), textScaler: doubleTextScaler),
    );
    await tester.pumpAndSettle();

    expect(tester.takeException(), isNull);
  });
}
