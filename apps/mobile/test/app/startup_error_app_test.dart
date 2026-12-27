import 'dart:async';

import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:relay/app/bootstrap.dart';
import 'package:relay/app/once_async.dart';
import 'package:relay/app/startup_error_app.dart';
import 'package:relay/core/errors/relay_failure.dart';
import 'package:relay/core/ui/brand/relay_splash.dart';
import 'package:relay/core/ui/theme/relay_look.dart';
import 'package:relay/core/ui/theme/app_theme.dart';
import 'package:relay/services/secure_storage/look_store.dart';

import '../services/secure_storage/session_store_test.dart'
    show FakeKeyValueStore;

import '../services/engine/engine_service_test.dart';
import '../support/fakes.dart';

class _OnceBridge extends FakeEngineBridge {
  final _once = OnceAsync();
  var initCalls = 0;

  @override
  Future<void> init() => _once.run(() async {
    if (++initCalls > 1) throw StateError('initialized twice');
    await super.init();
  });
}

class _CountingStore extends FakeSessionStore {
  var reads = 0;

  @override
  Future<String?> readServerUrl() async {
    reads += 1;
    return super.readServerUrl();
  }
}

class _FailingReadStore extends FakeSessionStore {
  @override
  Future<String?> readServerUrl() async =>
      throw const RelayFailure(RelayErrorCode.storage);
}

class _FailOnceStartBridge extends _OnceBridge {
  var startCalls = 0;

  @override
  void start({
    required String serverUrl,
    required String platform,
    String? deviceName,
  }) {
    if (++startCalls == 1) {
      throw const RelayFailure(RelayErrorCode.internal);
    }
    super.start(
      serverUrl: serverUrl,
      platform: platform,
      deviceName: deviceName,
    );
  }
}

void main() {
  testWidgets('stored look is used on the first loading and error frames', (
    tester,
  ) async {
    final storage = FakeKeyValueStore();
    await LookStore(storage).write(RelayLook.sunset);
    final look = await LookStore(storage).read();
    final startup = Completer<AppServices>();
    await tester.pumpWidget(
      StartupGate(
        look: look,
        bootstrap: () => startup.future,
        appBuilder: (_) => const SizedBox(),
      ),
    );
    expect(
      Theme.of(tester.element(find.byType(RelaySplash))).colorScheme,
      AppTheme.forLook(RelayLook.sunset).colorScheme,
    );
    startup.completeError(StateError('startup'));
    await tester.pump();
    await tester.pump();
    expect(
      Theme.of(tester.element(find.text('Try again'))).colorScheme,
      AppTheme.forLook(RelayLook.sunset).colorScheme,
    );
  });

  testWidgets(
    'silent session stream reaches startup retry after its deadline',
    (tester) async {
      final silent = Completer<void>();
      final bridge = FakeEngineBridge()..initialReadGate = silent;
      AppServices? services;
      await tester.pumpWidget(
        StartupGate(
          bootstrap: () async => services = await bootstrap(
            sessionStore: FakeSessionStore(),
            bridge: bridge,
            platform: 'android',
            deviceName: 'Relay Android',
          ),
          appBuilder: (_) => const MaterialApp(home: Text('Normal app')),
        ),
      );
      await tester.pump();
      expect(find.byType(RelaySplash), findsOneWidget);
      expect(find.text('Normal app'), findsNothing);
      await tester.pump(const Duration(seconds: 10));
      await tester.pump();
      expect(find.text("Relay couldn't start"), findsOneWidget);
      expect(bridge.sessionCancellations, 1);
      expect(bridge.calls, contains('shutdown'));

      bridge.initialReadGate = null;
      await tester.tap(find.text('Try again'));
      await tester.pumpAndSettle();
      expect(find.text('Normal app'), findsOneWidget);
      expect(tester.takeException(), isNull);
      silent.complete();
      addTearDown(services!.engineService.dispose);
    },
  );

  testWidgets('repeated startup failures are handled', (tester) async {
    await tester.pumpWidget(
      StartupGate(
        bootstrap: () async => throw StateError('failure'),
        appBuilder: (_) => const SizedBox(),
      ),
    );
    await tester.pumpAndSettle();
    await tester.tap(find.text('Try again'));
    await tester.pumpAndSettle();
    expect(tester.takeException(), isNull);
    expect(find.text("Relay couldn't start"), findsOneWidget);
  });

  testWidgets(
    'retry after a failed engine start reuses bridge initialization',
    (tester) async {
      final bridge = _FailOnceStartBridge();
      final store = _CountingStore()..serverUrl = 'http://127.0.0.1:8080';
      AppServices? services;
      await tester.pumpWidget(
        StartupGate(
          bootstrap: () async => services = await bootstrap(
            sessionStore: store,
            bridge: bridge,
            platform: 'android',
            deviceName: 'Relay Android',
          ),
          appBuilder: (_) => const MaterialApp(home: Text('Normal app')),
        ),
      );
      await tester.pumpAndSettle();
      expect(find.text("Relay couldn't start"), findsOneWidget);
      expect(bridge.initCalls, 1);
      await tester.tap(find.text('Try again'));
      await tester.pumpAndSettle();
      expect(find.text('Normal app'), findsOneWidget);
      expect(bridge.initCalls, 1);
      expect(store.reads, 2);
      addTearDown(services!.engineService.dispose);
    },
  );

  testWidgets(
    'a failed secure-storage read at startup does not show the startup error',
    (tester) async {
      final bridge = FakeEngineBridge();
      final store = _FailingReadStore()..serverUrl = 'http://127.0.0.1:8080';
      AppServices? services;
      await tester.pumpWidget(
        StartupGate(
          bootstrap: () async => services = await bootstrap(
            sessionStore: store,
            bridge: bridge,
            platform: 'android',
            deviceName: 'Relay Android',
          ),
          appBuilder: (_) => const MaterialApp(home: Text('Normal app')),
        ),
      );
      await tester.pumpAndSettle();
      expect(find.text("Relay couldn't start"), findsNothing);
      expect(find.text('Normal app'), findsOneWidget);
      expect(bridge.startedUrls, isEmpty);
      addTearDown(services!.engineService.dispose);
    },
  );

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

  testWidgets('error screen defaults to Fresh in system dark mode', (
    tester,
  ) async {
    tester.platformDispatcher.platformBrightnessTestValue = Brightness.dark;
    addTearDown(tester.platformDispatcher.clearPlatformBrightnessTestValue);
    await tester.pumpWidget(StartupErrorApp(onRetry: () {}));
    await tester.pumpAndSettle();
    expect(
      Theme.of(tester.element(find.text('Try again'))).brightness,
      Brightness.light,
    );
  });

  for (final brightness in Brightness.values) {
    testWidgets('error screen supports 200% text in $brightness', (
      tester,
    ) async {
      tester.platformDispatcher.platformBrightnessTestValue = brightness;
      addTearDown(tester.platformDispatcher.clearPlatformBrightnessTestValue);
      tester.platformDispatcher.textScaleFactorTestValue = 2;
      addTearDown(tester.platformDispatcher.clearTextScaleFactorTestValue);
      await tester.pumpWidget(
        StartupErrorApp(
          onRetry: () {},
          look: brightness == Brightness.light
              ? RelayLook.fresh
              : RelayLook.pop,
        ),
      );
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
