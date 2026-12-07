import 'dart:async';

import 'package:flutter_test/flutter_test.dart';
import 'package:relay_bridge_spike_app/bridge/generated/api.dart';
import 'package:relay_bridge_spike_app/bridge/generated/frb_generated.dart';
import 'package:relay_bridge_spike_app/main.dart';

class FakeRustLibApi implements RustLibApi {
  final StreamController<BridgeEvent> _controller = StreamController<BridgeEvent>.broadcast();
  var _state = 'Stopped';
  var _startCount = BigInt.zero;
  var _reconnectCount = BigInt.zero;
  var _seq = BigInt.zero;

  BridgeSnapshot _snap() => BridgeSnapshot(
        state: _state,
        runtimeCount: BigInt.one,
        startCount: _startCount,
        activeTasks: _state == 'Online' ? BigInt.one : BigInt.zero,
        socketOpen: _state == 'Online',
        reconnectCount: _reconnectCount,
        workerThreads: BigInt.two,
        eventSeq: _seq,
        coalescedDrops: BigInt.zero,
      );

  @override
  BridgeSnapshot crateApiGetEngineSnapshot() => _snap();

  @override
  Future<BridgeSnapshot> crateApiStartEngine({required BridgeConfig config}) async {
    if (_state == 'Stopped') {
      _startCount += BigInt.one;
      _state = 'Online';
    }
    _seq += BigInt.one;
    _controller.add(BridgeEvent(kind: 'state_changed', seq: _seq, detail: _state));
    return _snap();
  }

  @override
  Future<BridgeSnapshot> crateApiPauseEngine() async {
    _state = 'Paused';
    _seq += BigInt.one;
    _controller.add(BridgeEvent(kind: 'state_changed', seq: _seq, detail: _state));
    return _snap();
  }

  @override
  Future<BridgeSnapshot> crateApiResumeEngine() async {
    _state = 'Online';
    _reconnectCount += BigInt.one;
    _seq += BigInt.one;
    _controller.add(BridgeEvent(kind: 'state_changed', seq: _seq, detail: _state));
    return _snap();
  }

  @override
  Future<BridgeSnapshot> crateApiShutdownEngine() async {
    _state = 'Stopped';
    _seq += BigInt.one;
    _controller.add(BridgeEvent(kind: 'state_changed', seq: _seq, detail: _state));
    return _snap();
  }

  @override
  Stream<BridgeEvent> crateApiSubscribeEvents() => _controller.stream;

  @override
  Future<void> crateApiTriggerTestPanic() async {
    throw const BridgeError.internalPanic(
      code: 'internal_panic',
      message: 'An unexpected internal error occurred',
    );
  }

  void dispose() {
    unawaited(_controller.close());
  }
}

void main() {
  setUpAll(() {
    RustLib.initMock(api: FakeRustLibApi());
  });

  testWidgets('BridgeSpikeScreen handles start, pause/resume, and typed panic error', (tester) async {
    await tester.pumpWidget(const BridgeSpikeApp());
    await tester.pumpAndSettle();

    expect(find.text('State: Online'), findsOneWidget);
    expect(find.text('Socket open: true | Reconnects: 0'), findsOneWidget);

    await tester.tap(find.text('Pause'));
    await tester.pumpAndSettle();
    expect(find.text('State: Paused'), findsOneWidget);
    expect(find.text('Socket open: false | Reconnects: 0'), findsOneWidget);

    await tester.tap(find.text('Resume'));
    await tester.pumpAndSettle();
    expect(find.text('State: Online'), findsOneWidget);
    expect(find.text('Socket open: true | Reconnects: 1'), findsOneWidget);

    await tester.tap(find.text('Trigger Panic'));
    await tester.pumpAndSettle();
    expect(find.text('[internal_panic] An unexpected internal error occurred'), findsOneWidget);
  });
}
