//! Lifecycle calls are synchronous; `engine_begin_shutdown` runs shutdown on
//! a dedicated OS thread so the UI thread never waits for cleanup.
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

/// Progress of an asynchronous `engine_begin_shutdown` call.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShutdownStatus {
    /// No shutdown has been started since the last engine start.
    None,
    /// Shutdown is running on a dedicated OS thread.
    Running,
    /// Shutdown completed and the engine is `Stopped`.
    Done,
    /// Shutdown failed or panicked; the engine cannot restart in-process.
    Failed,
}

impl From<relay_core::ShutdownStatus> for ShutdownStatus {
    fn from(status: relay_core::ShutdownStatus) -> Self {
        match status {
            relay_core::ShutdownStatus::None => Self::None,
            relay_core::ShutdownStatus::Running => Self::Running,
            relay_core::ShutdownStatus::Done => Self::Done,
            relay_core::ShutdownStatus::Failed => Self::Failed,
            _ => Self::Failed,
        }
    }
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

/// Start cancelling and draining all native work on a dedicated OS thread.
#[frb(sync)]
pub fn engine_begin_shutdown() -> Result<(), BridgeError> {
    guard(|| Ok(EngineRuntime::global()?.begin_shutdown()?))
}

/// Read the current status of `engine_begin_shutdown` without waiting.
#[frb(sync)]
pub fn engine_shutdown_status() -> Result<ShutdownStatus, BridgeError> {
    guard(|| Ok(EngineRuntime::global()?.shutdown_status()?.into()))
}
