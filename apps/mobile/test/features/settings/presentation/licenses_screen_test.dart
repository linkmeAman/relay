import 'package:flutter_test/flutter_test.dart';
import 'package:relay/features/settings/presentation/screens/licenses_screen.dart';

import '../../../support/pump.dart';

void main() {
  testWidgets('licenses shows its title', (tester) async {
    await tester.pumpWidget(relayTestApp(const LicensesScreen()));
    await tester.pumpAndSettle();

    expect(find.text('Open-source licenses'), findsOneWidget);
  });

  testWidgets('licenses fits at 200% text', (tester) async {
    await tester.pumpWidget(
      relayTestApp(const LicensesScreen(), textScaler: doubleTextScaler),
    );
    await tester.pumpAndSettle();

    expect(tester.takeException(), isNull);
  });
}
