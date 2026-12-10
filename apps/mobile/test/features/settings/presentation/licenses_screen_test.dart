import 'package:flutter/foundation.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:relay/core/ui/brand/relay_mark.dart';
import 'package:relay/core/ui/theme/relay_font_licenses.dart';
import 'package:relay/features/settings/presentation/screens/licenses_screen.dart';

import '../../../support/pump.dart';

void main() {
  tearDown(LicenseRegistry.reset);

  testWidgets('licenses shows its title', (tester) async {
    await tester.pumpWidget(relayTestApp(const LicensesScreen()));
    await tester.pumpAndSettle();

    expect(find.text('Licenses'), findsOneWidget);
  });

  testWidgets('licenses wraps the license page with the Relay mark and name', (
    tester,
  ) async {
    await tester.pumpWidget(relayTestApp(const LicensesScreen()));
    await tester.pumpAndSettle();

    final page = tester.widget<LicensePage>(find.byType(LicensePage));
    expect(page.applicationName, 'Relay');
    expect(page.applicationVersion, 'dev');
    final mark = tester.widget<RelayMark>(find.byType(RelayMark));
    expect(mark.size, LicensesScreen.markSize);
    expect(find.text('Relay'), findsOneWidget);
  });

  testWidgets('licenses list the bundled Inter and Sora fonts', (tester) async {
    RelayFontLicenses.register();
    await tester.pumpWidget(relayTestApp(const LicensesScreen()));
    await tester.runAsync(
      () => Future<void>.delayed(const Duration(milliseconds: 200)),
    );
    await tester.pumpAndSettle();

    expect(find.text('Inter'), findsOneWidget);
    expect(find.text('Sora'), findsOneWidget);
  });

  testWidgets('licenses fits at 200% text', (tester) async {
    await tester.pumpWidget(
      relayTestApp(const LicensesScreen(), textScaler: doubleTextScaler),
    );
    await tester.pumpAndSettle();

    expect(tester.takeException(), isNull);
  });
}
