import '../bridge/generated/api.dart' as bridge;
import '../bridge/generated/api/account.dart' as bridge_account;
import '../bridge/generated/api/engine.dart' as bridge_engine;
import '../bridge/generated/frb_generated.dart';
import '../core/errors/bridge_error_mapper.dart';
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
  void shutdown() => guardBridgeSync(
    bridge_engine.engineShutdown,
    unwrapBridgeError: _unwrapBridgeError,
  );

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
