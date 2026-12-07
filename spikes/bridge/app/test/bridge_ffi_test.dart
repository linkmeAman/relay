import 'dart:async';
import 'dart:io';

import 'package:flutter_rust_bridge/flutter_rust_bridge_for_generated.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:relay_bridge_spike_app/bridge/generated/api.dart';
import 'package:relay_bridge_spike_app/main.dart';

String _dylibPath() {
  final candidates = <String>[
    '../engine/target/debug/librelay_bridge_spike.dylib',
    'spikes/bridge/engine/target/debug/librelay_bridge_spike.dylib',
  ];
  for (final path in candidates) {
    if (File(path).existsSync()) {
      return File(path).absolute.path;
    }
  }
  throw StateError('Built librelay_bridge_spike.dylib not found from ${Directory.current.path}');
}

void main() {
  setUpAll(() async {
    await ensureBridgeInitialized(
      externalLibrary: ExternalLibrary.open(_dylibPath()),
    );
  });

  test('Dart <-> Rust FFI verifies idempotent start, stream, pause/resume, panic guard, shutdown', () async {
    final events = <BridgeEvent>[];
    final ready = Completer<void>();
    final sub = subscribeEvents().listen((event) {
      events.add(event);
      if (event.kind == 'state_changed' && event.detail == 'Stopped' && !ready.isCompleted) {
        ready.complete();
      }
    });

    const config = BridgeConfig(
      dbPath: ':memory:',
      endpoint: 'wss://relay.local/v1/ws',
      simulateOffline: false,
    );

    final s1 = await startEngine(config: config);
    expect(s1.state, 'Online');
    expect(s1.runtimeCount, BigInt.one);
    expect(s1.workerThreads, BigInt.two);
    expect(s1.startCount, BigInt.one);
    expect(s1.activeTasks, BigInt.one);
    expect(s1.socketOpen, isTrue);

    // Hot-restart re-invocation must reattach without duplicating runtime or tasks (CE-005, CE-010).
    final s2 = await startEngine(config: config);
    expect(s2.state, 'Online');
    expect(s2.runtimeCount, BigInt.one);
    expect(s2.startCount, BigInt.one);
    expect(s2.activeTasks, BigInt.one);

    final paused = await pauseEngine();
    expect(paused.state, 'Paused');
    expect(paused.socketOpen, isFalse);
    expect(paused.activeTasks, BigInt.zero);

    final resumed = await resumeEngine();
    expect(resumed.state, 'Online');
    expect(resumed.socketOpen, isTrue);
    expect(resumed.reconnectCount, BigInt.one);
    expect(resumed.activeTasks, BigInt.one);

    // Triggering a Rust panic must return a typed BridgeError without crashing the Dart host (CE-014, CE-015).
    await expectLater(
      triggerTestPanic(),
      throwsA(
        isA<BridgeError_InternalPanic>()
            .having((e) => e.code, 'code', 'internal_panic')
            .having((e) => e.message, 'message', isNot(contains('do_not_leak'))),
      ),
    );

    final stopped = await shutdownEngine();
    expect(stopped.state, 'Stopped');
    expect(stopped.socketOpen, isFalse);
    expect(stopped.activeTasks, BigInt.zero);

    final syncSnap = getEngineSnapshot();
    expect(syncSnap.state, 'Stopped');

    await ready.future.timeout(const Duration(seconds: 5));
    await sub.cancel();

    expect(events.any((e) => e.kind == 'snapshot'), isTrue);
    expect(events.any((e) => e.kind == 'storage_flushed'), isTrue);
    expect(events.any((e) => e.kind == 'state_changed' && e.detail == 'Paused'), isTrue);
    expect(events.any((e) => e.kind == 'state_changed' && e.detail == 'Online'), isTrue);
    expect(events.any((e) => e.kind == 'state_changed' && e.detail == 'Stopped'), isTrue);
  });
}
