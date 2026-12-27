import 'dart:async';

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:relay/core/l10n/app_localizations.dart';
import 'package:relay/core/ui/theme/app_theme.dart';
import 'package:relay/core/ui/theme/look_controller.dart';
import 'package:relay/core/ui/theme/relay_look.dart';
import 'package:relay/features/settings/presentation/screens/look_screen.dart';

void main() {
  testWidgets('cards expose selected radio semantics and change choice', (
    tester,
  ) async {
    final semantics = tester.ensureSemantics();
    await tester.pumpWidget(
      ProviderScope(
        child: MaterialApp(
          theme: AppTheme.forLook(RelayLook.fresh),
          localizationsDelegates: AppLocalizations.localizationsDelegates,
          supportedLocales: AppLocalizations.supportedLocales,
          home: const LookScreen(),
        ),
      ),
    );
    expect(
      tester.getSemantics(find.bySemanticsLabel('Fresh')),
      matchesSemantics(
        label: 'Fresh',
        hasCheckedState: true,
        isChecked: true,
        isInMutuallyExclusiveGroup: true,
        isSelected: true,
        hasSelectedState: true,
        isButton: true,
        hasTapAction: true,
      ),
    );
    await tester.tap(find.text('Sunset'));
    await tester.pump();
    expect(
      tester.getSemantics(find.bySemanticsLabel('Sunset')),
      matchesSemantics(
        label: 'Sunset',
        hasCheckedState: true,
        isChecked: true,
        isInMutuallyExclusiveGroup: true,
        isSelected: true,
        hasSelectedState: true,
        isButton: true,
        hasTapAction: true,
      ),
    );
    semantics.dispose();
  });

  testWidgets('320 dp at 200% text scrolls without overflow', (tester) async {
    tester.view.physicalSize = const Size(320, 640);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    await tester.pumpWidget(
      ProviderScope(
        child: MaterialApp(
          theme: AppTheme.forLook(RelayLook.fresh),
          localizationsDelegates: AppLocalizations.localizationsDelegates,
          supportedLocales: AppLocalizations.supportedLocales,
          builder: (context, child) => MediaQuery(
            data: MediaQuery.of(context)
                .copyWith(textScaler: const TextScaler.linear(2)),
            child: child!,
          ),
          home: const LookScreen(),
        ),
      ),
    );
    await tester.drag(find.byType(Scrollable).first, const Offset(0, -600));
    await tester.pumpAndSettle();
    expect(find.text('Saved on this phone only.'), findsOneWidget);
    expect(tester.takeException(), isNull);
  });

  testWidgets('failure offers retry', (tester) async {
    var fail = true;
    await tester.pumpWidget(
      ProviderScope(
        overrides: [
          saveLookProvider.overrideWithValue((look) async {
            if (fail) throw StateError('storage');
          }),
        ],
        child: MaterialApp(
          theme: AppTheme.forLook(RelayLook.fresh),
          localizationsDelegates: AppLocalizations.localizationsDelegates,
          supportedLocales: AppLocalizations.supportedLocales,
          home: const LookScreen(),
        ),
      ),
    );
    await tester.tap(find.text('Pop'));
    await tester.pumpAndSettle();
    expect(
      find.text(
        "Couldn't save your choice on this phone. It applies until Relay closes.",
      ),
      findsOneWidget,
    );
    fail = false;
    await tester.tap(find.text('Try again'));
    await tester.pumpAndSettle();
    expect(find.text('Try again'), findsNothing);
  });

  testWidgets('a timed out save reports failure and allows another choice', (
    tester,
  ) async {
    final hanging = Completer<void>();
    final calls = <RelayLook>[];
    await tester.pumpWidget(
      ProviderScope(
        overrides: [
          saveLookProvider.overrideWithValue((look) {
            calls.add(look);
            return look == RelayLook.sunset
                ? hanging.future
                : Future<void>.value();
          }),
        ],
        child: MaterialApp(
          theme: AppTheme.forLook(RelayLook.fresh),
          localizationsDelegates: AppLocalizations.localizationsDelegates,
          supportedLocales: AppLocalizations.supportedLocales,
          home: const LookScreen(),
        ),
      ),
    );
    await tester.tap(find.text('Sunset'));
    await tester.pump();
    await tester.pump(const Duration(seconds: 5));
    expect(
      find.text(
        "Couldn't save your choice on this phone. It applies until Relay closes.",
      ),
      findsOneWidget,
    );
    await tester.ensureVisible(find.text('Pop'));
    await tester.pump();
    await tester.tap(find.text('Pop'));
    await tester.pump();
    expect(calls, [RelayLook.sunset, RelayLook.pop]);
    expect(find.text('Try again'), findsNothing);
  });
}
