import '../bridge/generated/api.dart' as bridge;
import '../bridge/generated/api/account.dart' as bridge_account;
import '../bridge/generated/api/engine.dart' as bridge_engine;
import '../bridge/generated/frb_generated.dart';
import '../core/errors/bridge_error_mapper.dart';
import '../core/errors/relay_failure.dart';
import '../services/engine/engine_service.dart';
import '../services/secure_storage/session_store.dart';
import 'once_async.dart';

BridgeErrorFields? _unwrapBridgeError(Object error) {
  if (error is bridge.BridgeError) {
    return (code: error.code, message: error.message);
  }
  return null;
}

/// Concrete [EngineBridge] wired in `main.dart` / `app/` bootstrap (UIA-015).
class FrbEngineBridge implements EngineBridge {
  const FrbEngineBridge();

  /// Native shutdown drains tasks for 5 s before aborting; 8 s gives room for
  /// teardown and storage cleanup without freezing the UI on a hung database.
  /// Counted in polls on purpose: time in which the app is suspended does not
  /// use the limit up, and a stop that finished meanwhile still counts.
  static const Duration shutdownLimit = Duration(seconds: 8);

  /// Polling interval while waiting for native shutdown completion.
  static const Duration shutdownPollInterval = Duration(milliseconds: 50);

  static final _init = OnceAsync();

  @override
  Future<void> init() => _init.run(RustLib.init);

  @override
  void start({
    required String serverUrl,
    required String platform,
    String? deviceName,
  }) {
    guardBridgeSync(
      () => bridge_engine.engineStart(
        config: bridge_engine.EngineConfig(
          serverUrl: serverUrl,
          platform: platform,
          deviceName: deviceName,
        ),
      ),
      unwrapBridgeError: _unwrapBridgeError,
    );
  }

  @override
  void pause() => guardBridgeSync(
    bridge_engine.enginePause,
    unwrapBridgeError: _unwrapBridgeError,
  );

  @override
  void resume() => guardBridgeSync(
    bridge_engine.engineResume,
    unwrapBridgeError: _unwrapBridgeError,
  );

  @override
  Future<void> shutdown() async {
    guardBridgeSync(
      bridge_engine.engineBeginShutdown,
      unwrapBridgeError: _unwrapBridgeError,
    );
    return _awaitShutdownDone();
  }

  @override
  EngineShutdownStatus shutdownStatus() => switch (guardBridgeSync(
    bridge_engine.engineShutdownStatus,
    unwrapBridgeError: _unwrapBridgeError,
  )) {
    bridge_engine.ShutdownStatus.none => EngineShutdownStatus.none,
    bridge_engine.ShutdownStatus.running => EngineShutdownStatus.running,
    bridge_engine.ShutdownStatus.done => EngineShutdownStatus.done,
    bridge_engine.ShutdownStatus.failed => EngineShutdownStatus.failed,
  };

  @override
  Future<void> waitForShutdown() => _awaitShutdownDone();

  Future<void> _awaitShutdownDone() async {
    var elapsed = Duration.zero;
    while (true) {
      switch (shutdownStatus()) {
        case EngineShutdownStatus.none:
        case EngineShutdownStatus.done:
          return;
        case EngineShutdownStatus.failed:
          throw const RelayFailure(RelayErrorCode.internal);
        case EngineShutdownStatus.running:
          if (elapsed >= shutdownLimit) {
            throw const RelayFailure(RelayErrorCode.internal);
          }
          await Future<void>.delayed(shutdownPollInterval);
          elapsed += shutdownPollInterval;
      }
    }
  }

  @override
  Stream<EngineSessionEvent> sessionStream() {
    return bridge_account.sessionStream().map((event) {
      final session = event.session;
      if (event.kind == bridge_account.SessionEventKind.rotated &&
          session != null) {
        return EngineSessionEvent.rotated(
          StoredSession(
            userId: session.userId,
            deviceId: session.deviceId,
            sessionId: session.sessionId,
            refreshToken: session.refreshToken,
          ),
        );
      }
      return const EngineSessionEvent.signedOut();
    });
  }
}
