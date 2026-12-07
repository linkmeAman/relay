import 'dart:async';
import 'dart:io';

import 'package:material_ui/material_ui.dart';
import 'package:flutter_rust_bridge/flutter_rust_bridge_for_generated.dart';

import 'bridge/generated/api.dart';
import 'bridge/generated/frb_generated.dart';

Future<void> ensureBridgeInitialized({ExternalLibrary? externalLibrary}) async {
  if (RustLib.instance.initialized) {
    return;
  }
  await RustLib.init(externalLibrary: externalLibrary);
}

Future<void> main() async {
  WidgetsFlutterBinding.ensureInitialized();
  await ensureBridgeInitialized();
  runApp(const BridgeSpikeApp());
}

class BridgeSpikeApp extends StatelessWidget {
  const BridgeSpikeApp({super.key, this.autoStart = true});

  final bool autoStart;

  @override
  Widget build(BuildContext context) {
    return MaterialApp(
      title: 'Relay Bridge Spike (REL-010)',
      theme: ThemeData(
        colorScheme: ColorScheme.fromSeed(seedColor: Colors.indigo),
        useMaterial3: true,
      ),
      home: BridgeSpikeScreen(autoStart: autoStart),
    );
  }
}

class BridgeSpikeScreen extends StatefulWidget {
  const BridgeSpikeScreen({super.key, this.autoStart = true});

  final bool autoStart;

  @override
  State<BridgeSpikeScreen> createState() => _BridgeSpikeScreenState();
}

class _BridgeSpikeScreenState extends State<BridgeSpikeScreen> {
  BridgeSnapshot? _snapshot;
  String? _lastError;
  final List<BridgeEvent> _events = <BridgeEvent>[];
  StreamSubscription<BridgeEvent>? _sub;
  bool _busy = false;

  BridgeConfig get _defaultConfig => BridgeConfig(
        dbPath: '${Directory.systemTemp.path}/relay_bridge_spike.db',
        endpoint: 'wss://relay.local/v1/ws',
        simulateOffline: false,
      );

  @override
  void initState() {
    super.initState();
    if (widget.autoStart) {
      unawaited(_startAndSubscribe());
    }
  }

  @override
  void dispose() {
    unawaited(_sub?.cancel());
    super.dispose();
  }

  Future<void> _startAndSubscribe() async {
    await _runAction(() async {
      _sub ??= subscribeEvents().listen(
        (event) {
          if (!mounted) return;
          setState(() {
            _events.insert(0, event);
            if (_events.length > 64) {
              _events.removeLast();
            }
          });
        },
        onError: (Object error) {
          if (!mounted) return;
          setState(() {
            _lastError = _formatError(error);
          });
        },
      );
      _snapshot = await startEngine(config: _defaultConfig);
    });
  }

  Future<void> _runAction(Future<void> Function() action) async {
    setState(() {
      _busy = true;
      _lastError = null;
    });
    try {
      await action();
    } catch (err) {
      _lastError = _formatError(err);
    } finally {
      if (mounted) {
        setState(() {
          _busy = false;
        });
      }
    }
  }

  String _formatError(Object err) {
    if (err is BridgeError) {
      return err.when(
        invalidState: (code, message) => '[$code] $message',
        runtimeFailure: (code, message) => '[$code] $message',
        storageFailure: (code, message) => '[$code] $message',
        internalPanic: (code, message) => '[$code] $message',
      );
    }
    return err.toString();
  }

  @override
  Widget build(BuildContext context) {
    final snap = _snapshot;
    return Scaffold(
      appBar: AppBar(title: const Text('Relay Bridge Spike')),
      body: Padding(
        padding: const EdgeInsets.all(16),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            Card(
              child: Padding(
                padding: const EdgeInsets.all(12),
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    Text('State: ${snap?.state ?? 'Uninitialized'}'),
                    Text('Runtimes: ${snap?.runtimeCount ?? 0} | Workers: ${snap?.workerThreads ?? 0}'),
                    Text('Start count: ${snap?.startCount ?? 0} | Active tasks: ${snap?.activeTasks ?? 0}'),
                    Text('Socket open: ${snap?.socketOpen ?? false} | Reconnects: ${snap?.reconnectCount ?? 0}'),
                    Text('Event seq: ${snap?.eventSeq ?? 0} | Coalesced drops: ${snap?.coalescedDrops ?? 0}'),
                  ],
                ),
              ),
            ),
            if (_lastError != null)
              Padding(
                padding: const EdgeInsets.only(top: 8),
                child: MaterialBanner(
                  content: Text(_lastError!),
                  actions: [
                    TextButton(
                      onPressed: () => setState(() => _lastError = null),
                      child: const Text('Dismiss'),
                    ),
                  ],
                ),
              ),
            const SizedBox(height: 12),
            Wrap(
              spacing: 8,
              runSpacing: 8,
              children: [
                FilledButton(
                  onPressed: _busy ? null : _startAndSubscribe,
                  child: const Text('Start / Reattach'),
                ),
                OutlinedButton(
                  onPressed: _busy
                      ? null
                      : () => _runAction(() async {
                            _snapshot = await pauseEngine();
                          }),
                  child: const Text('Pause'),
                ),
                OutlinedButton(
                  onPressed: _busy
                      ? null
                      : () => _runAction(() async {
                            _snapshot = await resumeEngine();
                          }),
                  child: const Text('Resume'),
                ),
                OutlinedButton(
                  onPressed: _busy
                      ? null
                      : () => _runAction(() async {
                            _snapshot = await shutdownEngine();
                          }),
                  child: const Text('Shutdown'),
                ),
                FilledButton.tonal(
                  onPressed: _busy
                      ? null
                      : () => _runAction(() async {
                            await triggerTestPanic();
                          }),
                  child: const Text('Trigger Panic'),
                ),
              ],
            ),
            const SizedBox(height: 12),
            const Text('Bounded Event Stream (latest first):'),
            const SizedBox(height: 4),
            Expanded(
              child: ListView.builder(
                itemCount: _events.length,
                itemBuilder: (context, index) {
                  final ev = _events[index];
                  return ListTile(
                    dense: true,
                    title: Text('#${ev.seq} ${ev.kind}'),
                    subtitle: Text(ev.detail),
                  );
                },
              ),
            ),
          ],
        ),
      ),
    );
  }
}
