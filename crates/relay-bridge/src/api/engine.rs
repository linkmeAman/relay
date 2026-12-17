//! Lifecycle calls are synchronous so shutdown drains from the host thread,
//! never from a task it is trying to join.
#![forbid(unsafe_code)]
use super::{BridgeError, guard};
use flutter_rust_bridge::frb;
use relay_core::EngineRuntime;

/// Configuration provided by the app's platform/bootstrap service.
#[derive(Clone)]
pub struct EngineConfig {
    /// Base URL of the Relay server, including the scheme.
    pub server_url: String,
    /// `android` or `ios`; selects the platform-specific transport roots.
    pub platform: String,
    /// Human-readable device name shown in the device list.
    pub device_name: Option<String>,
}

/// Initialize or reattach to the one process-wide engine.
#[frb(sync)]
pub fn engine_start(config: EngineConfig) -> Result<(), BridgeError> {
    guard(|| {
        EngineRuntime::start(relay_core::EngineConfig {
            server_url: config.server_url,
            platform: config.platform,
            device_name: config.device_name,
        })?;
        Ok(())
    })
}

/// Pause the account-only lifecycle; socket/storage behavior arrives with chat.
#[frb(sync)]
pub fn engine_pause() -> Result<(), BridgeError> {
    guard(|| Ok(EngineRuntime::global()?.pause()?))
}

/// Resume from Paused.
#[frb(sync)]
pub fn engine_resume() -> Result<(), BridgeError> {
    guard(|| Ok(EngineRuntime::global()?.resume()?))
}

/// Cancel and drain all native work with the engine's bounded shutdown policy.
#[frb(sync)]
pub fn engine_shutdown() -> Result<(), BridgeError> {
    guard(|| Ok(EngineRuntime::global()?.shutdown()?))
}
