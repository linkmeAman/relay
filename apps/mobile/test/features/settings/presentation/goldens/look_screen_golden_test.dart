import 'dart:io';

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:relay/core/l10n/app_localizations.dart';
import 'package:relay/core/ui/theme/app_theme.dart';
import 'package:relay/core/ui/theme/look_controller.dart';
import 'package:relay/core/ui/theme/relay_look.dart';
import 'package:relay/features/settings/presentation/screens/look_screen.dart';

import '../../../../core/ui/goldens/golden_harness.dart';

void main() {
  setUpAll(loadGoldenFonts);
  for (final look in RelayLook.values) {
    testWidgets('Look page ${look.name}', (tester) async {
      tester.view.physicalSize = const Size(392, 800);
      tester.view.devicePixelRatio = 1;
      addTearDown(tester.view.reset);
      await tester.pumpWidget(
        ProviderScope(
          overrides: [initialLookProvider.overrideWithValue(look)],
          child: MaterialApp(
            theme: AppTheme.forLook(look),
            localizationsDelegates: AppLocalizations.localizationsDelegates,
            supportedLocales: AppLocalizations.supportedLocales,
            home: const LookScreen(),
          ),
        ),
      );
      await tester.pumpAndSettle();
      expect(tester.takeException(), isNull);
      if (Platform.isLinux) {
        await expectLater(
          find.byType(LookScreen),
          matchesGoldenFile('screens/${look.name}_look_392x800.png'),
        );
      }
    });
  }
}
