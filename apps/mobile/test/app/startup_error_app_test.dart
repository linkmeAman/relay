import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:relay/app/bootstrap.dart';
import 'package:relay/app/startup_error_app.dart';

import '../services/engine/engine_service_test.dart';
import '../support/fakes.dart';

void main() {
  testWidgets('retry starts the normal app after failure', (tester) async {
    var attempts = 0;
    final services = await bootstrap(
      sessionStore: FakeSessionStore(),
      bridge: FakeEngineBridge(),
      platform: 'android',
      deviceName: 'Relay Android',
    );
    addTearDown(services.engineService.dispose);
    await tester.pumpWidget(
      StartupGate(
        bootstrap: () async {
          if (++attempts == 1) throw StateError('failure');
          return services;
        },
        appBuilder: (_) => const MaterialApp(home: Text('Normal app')),
      ),
    );
    await tester.pumpAndSettle();
    expect(find.text("Relay couldn't start"), findsOneWidget);
    await tester.tap(find.text('Try again'));
    await tester.pumpAndSettle();
    expect(attempts, 2);
    expect(find.text('Normal app'), findsOneWidget);
    expect(find.text("Relay couldn't start"), findsNothing);
  });

  for (final brightness in Brightness.values) {
    testWidgets('error screen supports 200% text in $brightness', (
      tester,
    ) async {
      tester.platformDispatcher.platformBrightnessTestValue = brightness;
      addTearDown(tester.platformDispatcher.clearPlatformBrightnessTestValue);
      tester.platformDispatcher.textScaleFactorTestValue = 2;
      addTearDown(tester.platformDispatcher.clearTextScaleFactorTestValue);
      await tester.pumpWidget(StartupErrorApp(onRetry: () {}));
      await tester.pumpAndSettle();
      expect(find.text("Relay couldn't start"), findsOneWidget);
      expect(find.text('Try again'), findsOneWidget);
      expect(tester.takeException(), isNull);
      expect(
        Theme.of(tester.element(find.text('Try again'))).brightness,
        brightness,
      );
    });
  }
}
