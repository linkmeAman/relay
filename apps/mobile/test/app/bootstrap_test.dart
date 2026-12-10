import 'package:flutter/widgets.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:relay/app/bootstrap.dart';
import 'package:relay/core/errors/relay_failure.dart';
import 'package:relay/services/engine/engine_service.dart';
import 'package:relay/services/secure_storage/session_store.dart';

import '../services/engine/engine_service_test.dart';
import '../support/fakes.dart';

class _FailingInitBridge extends FakeEngineBridge {
  @override
  Future<void> init() async {
    throw const RelayFailure(RelayErrorCode.internal, 'init failed');
  }
}

class _FailingReadServerStore extends FakeSessionStore {
  @override
  Future<String?> readServerUrl() async {
    throw const RelayFailure(RelayErrorCode.storage, 'keychain failed');
  }
}

void main() {
  tearDown(() => debugDefaultServerUrlOverride = null);

  test('a valid stored server starts the engine', () async {
    final bridge = FakeEngineBridge();
    final store = FakeSessionStore()..serverUrl = 'http://127.0.0.1:8080';
    final services = await bootstrap(
      sessionStore: store,
      bridge: bridge,
      platform: 'android',
      deviceName: 'Relay Android',
    );
    addTearDown(services.engineService.dispose);

    expect(services.engineService.serverConfigured, isTrue);
    expect(services.engineService.currentServerUrl, 'http://127.0.0.1:8080');
    expect(bridge.startedUrls, ['http://127.0.0.1:8080']);
  });

  test(
    'an invalid stored server does not throw and leaves no server',
    () async {
      final bridge = FakeEngineBridge()..invalidUrls.add('not-a-url');
      final store = FakeSessionStore()..serverUrl = 'not-a-url';
      final services = await bootstrap(
        sessionStore: store,
        bridge: bridge,
        platform: 'android',
        deviceName: 'Relay Android',
      );
      addTearDown(services.engineService.dispose);

      // The app starts anyway; Welcome then asks for a server (`ADR-033` §2).
      expect(services.engineService.serverConfigured, isFalse);
      expect(bridge.startedUrls, isEmpty);
    },
  );

  test('a release build with no default server starts nothing', () async {
    debugDefaultServerUrlOverride = '';
    final bridge = FakeEngineBridge();
    final services = await bootstrap(
      sessionStore: FakeSessionStore(),
      bridge: bridge,
      platform: 'android',
      deviceName: 'Relay Android',
    );
    addTearDown(services.engineService.dispose);

    expect(services.engineService.serverConfigured, isFalse);
    expect(bridge.calls, ['init']);
  });

  testWidgets('the app tree shares the one engine and session store', (
    tester,
  ) async {
    final store = FakeSessionStore()..serverUrl = 'http://127.0.0.1:8080';
    final services = await bootstrap(
      sessionStore: store,
      bridge: FakeEngineBridge(),
      platform: 'android',
      deviceName: 'Relay Android',
    );
    addTearDown(services.engineService.dispose);
    EngineService? seenEngine;
    SessionStore? seenStore;

    await tester.pumpWidget(
      services.app(
        Consumer(
          builder: (context, ref, child) {
            seenEngine = ref.watch(engineServiceProvider);
            seenStore = ref.watch(sessionStoreProvider);
            return const SizedBox.shrink();
          },
        ),
      ),
    );

    expect(seenEngine, same(services.engineService));
    expect(seenStore, same(store));
  });

  test(
    'bridge init failure propagates instead of entering no-server flow',
    () async {
      await expectLater(
        bootstrap(
          sessionStore: FakeSessionStore(),
          bridge: _FailingInitBridge(),
          platform: 'android',
          deviceName: 'Relay Android',
        ),
        throwsA(
          isA<RelayFailure>().having(
            (f) => f.code,
            'code',
            RelayErrorCode.internal,
          ),
        ),
      );
    },
  );

  test(
    'server URL storage failure propagates instead of entering no-server flow',
    () async {
      await expectLater(
        bootstrap(
          sessionStore: _FailingReadServerStore(),
          bridge: FakeEngineBridge(),
          platform: 'android',
          deviceName: 'Relay Android',
        ),
        throwsA(
          isA<RelayFailure>().having(
            (f) => f.code,
            'code',
            RelayErrorCode.storage,
          ),
        ),
      );
    },
  );
}
