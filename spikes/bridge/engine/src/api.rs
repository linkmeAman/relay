use std::future::Future;
use std::panic::{self, AssertUnwindSafe};

use flutter_rust_bridge::for_generated::{
    BaseAsyncRuntime, NoOpErrorListener, SimpleExecutor, SimpleHandler, SimpleThreadPool,
};
use flutter_rust_bridge::frb;
use futures::FutureExt;

use crate::frb_generated::StreamSink;
use crate::runtime::{EngineConfig, EngineError, EngineEvent, EngineRuntime, EngineSnapshot};

/// Bridges `flutter_rust_bridge` async tasks onto the single `EngineRuntime` Tokio pool (CE-005).
#[frb(ignore)]
pub struct EngineAsyncRuntime;

impl BaseAsyncRuntime for EngineAsyncRuntime {
    fn spawn<F>(&self, future: F) -> flutter_rust_bridge::JoinHandle<F::Output>
    where
        F: Future + Send + 'static,
        F::Output: Send + 'static,
    {
        match EngineRuntime::global() {
            Ok(engine) => engine.tokio_handle().spawn(future),
            Err(err) => {
                #[allow(clippy::panic, reason = "unrecoverable process runtime init failure")]
                {
                    panic!("engine runtime unavailable: {err}");
                }
            }
        }
    }
}

#[frb(ignore)]
pub type EngineFrbHandler = SimpleHandler<
    SimpleExecutor<NoOpErrorListener, SimpleThreadPool, EngineAsyncRuntime>,
    NoOpErrorListener,
>;

flutter_rust_bridge::for_generated::lazy_static! {
    pub static ref FLUTTER_RUST_BRIDGE_HANDLER: EngineFrbHandler = SimpleHandler::new(
        SimpleExecutor::new(
            NoOpErrorListener,
            SimpleThreadPool::default(),
            EngineAsyncRuntime,
        ),
        NoOpErrorListener,
    );
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BridgeConfig {
    pub db_path: String,
    pub endpoint: String,
    pub simulate_offline: bool,
}

impl From<BridgeConfig> for EngineConfig {
    fn from(value: BridgeConfig) -> Self {
        Self {
            db_path: value.db_path,
            endpoint: value.endpoint,
            simulate_offline: value.simulate_offline,
        }
    }
}

/// Flat bridge-safe error enum without internal stack traces or secrets (CE-014, CE-015, SEC-001).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BridgeError {
    InvalidState { code: String, message: String },
    RuntimeFailure { code: String, message: String },
    StorageFailure { code: String, message: String },
    InternalPanic { code: String, message: String },
}

impl From<EngineError> for BridgeError {
    fn from(err: EngineError) -> Self {
        let code = err.code().to_owned();
        let message = err.to_string();
        match err {
            EngineError::InvalidTransition { .. } => Self::InvalidState { code, message },
            EngineError::Storage(_) => Self::StorageFailure { code, message },
            EngineError::RuntimeInit(_) | EngineError::ShutdownTimeout => {
                Self::RuntimeFailure { code, message }
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BridgeSnapshot {
    pub state: String,
    pub runtime_count: u64,
    pub start_count: u64,
    pub active_tasks: u64,
    pub socket_open: bool,
    pub reconnect_count: u64,
    pub worker_threads: u64,
    pub event_seq: u64,
    pub coalesced_drops: u64,
}

impl From<EngineSnapshot> for BridgeSnapshot {
    fn from(s: EngineSnapshot) -> Self {
        Self {
            state: s.state.as_str().to_owned(),
            runtime_count: s.runtime_count as u64,
            start_count: s.start_count as u64,
            active_tasks: s.active_tasks as u64,
            socket_open: s.socket_open,
            reconnect_count: s.reconnect_count as u64,
            worker_threads: s.worker_threads as u64,
            event_seq: s.event_seq,
            coalesced_drops: s.coalesced_drops,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BridgeEvent {
    pub kind: String,
    pub seq: u64,
    pub detail: String,
}

impl From<EngineEvent> for BridgeEvent {
    fn from(ev: EngineEvent) -> Self {
        match ev {
            EngineEvent::StateChanged { state, seq } => Self {
                kind: "state_changed".to_owned(),
                seq,
                detail: state.as_str().to_owned(),
            },
            EngineEvent::HeartbeatTick { seq, socket_open } => Self {
                kind: "heartbeat_tick".to_owned(),
                seq,
                detail: format!("socket_open={socket_open}"),
            },
            EngineEvent::StorageFlushed { seq } => Self {
                kind: "storage_flushed".to_owned(),
                seq,
                detail: "sqlcipher_checkpoint_ok".to_owned(),
            },
            EngineEvent::CoalescedChanges {
                latest_seq,
                dropped_count,
            } => Self {
                kind: "coalesced_changes".to_owned(),
                seq: latest_seq,
                detail: format!("dropped={dropped_count}"),
            },
        }
    }
}

fn panic_error() -> BridgeError {
    BridgeError::InternalPanic {
        code: "internal_panic".to_owned(),
        message: "An unexpected internal error occurred".to_owned(),
    }
}

async fn guard_async<F, T>(fut: F) -> Result<T, BridgeError>
where
    F: Future<Output = Result<T, BridgeError>>,
{
    match AssertUnwindSafe(fut).catch_unwind().await {
        Ok(res) => res,
        Err(_) => Err(panic_error()),
    }
}

fn guard_sync<F, T>(f: F) -> Result<T, BridgeError>
where
    F: FnOnce() -> Result<T, BridgeError> + panic::UnwindSafe,
{
    match panic::catch_unwind(f) {
        Ok(res) => res,
        Err(_) => Err(panic_error()),
    }
}

/// Initializes or reattaches to the single `EngineRuntime` (CE-005, CE-010).
#[frb]
pub async fn start_engine(config: BridgeConfig) -> Result<BridgeSnapshot, BridgeError> {
    guard_async(async move {
        let engine = EngineRuntime::global()?;
        let snap = engine.start(config.into()).await?;
        Ok(snap.into())
    })
    .await
}

/// Subscribes to bounded, coalescing engine events (CE-016).
#[frb]
pub async fn subscribe_events(sink: StreamSink<BridgeEvent>) -> Result<(), BridgeError> {
    guard_async(async move {
        let engine = EngineRuntime::global()?;
        let mut rx = engine.subscribe_events().await;
        let mut dirty = engine.subscribe_dirty();
        let initial = engine.snapshot().await;
        let _ = sink.add(BridgeEvent {
            kind: "snapshot".to_owned(),
            seq: initial.event_seq,
            detail: initial.state.as_str().to_owned(),
        });

        loop {
            tokio::select! {
                maybe_ev = rx.recv() => {
                    let Some(ev) = maybe_ev else {
                        break;
                    };
                    if sink.add(ev.into()).is_err() {
                        break;
                    }
                }
                changed = dirty.changed() => {
                    if changed.is_err() {
                        break;
                    }
                    // Coalesce bursty ticks when the bounded channel drops messages.
                    let latest_seq = *dirty.borrow();
                    let drops = engine.snapshot().await.coalesced_drops;
                    if drops > 0 && sink.add(BridgeEvent::from(EngineEvent::CoalescedChanges {
                        latest_seq,
                        dropped_count: drops,
                    })).is_err() {
                        break;
                    }
                }
            }
        }
        Ok(())
    })
    .await
}

/// Pauses network tasks, closes socket, and flushes SQLCipher storage (CE-011).
#[frb]
pub async fn pause_engine() -> Result<BridgeSnapshot, BridgeError> {
    guard_async(async move {
        let engine = EngineRuntime::global()?;
        let snap = engine.pause().await?;
        Ok(snap.into())
    })
    .await
}

/// Resumes from Paused with immediate reconnect (CE-012).
#[frb]
pub async fn resume_engine() -> Result<BridgeSnapshot, BridgeError> {
    guard_async(async move {
        let engine = EngineRuntime::global()?;
        let snap = engine.resume().await?;
        Ok(snap.into())
    })
    .await
}

/// Cancels tracked tasks with bounded timeout and stops engine (CE-013).
#[frb]
pub async fn shutdown_engine() -> Result<BridgeSnapshot, BridgeError> {
    guard_async(async move {
        let engine = EngineRuntime::global()?;
        let snap = engine.shutdown().await?;
        Ok(snap.into())
    })
    .await
}

/// Returns current engine lifecycle snapshot (sync entrypoint protected by catch_unwind, CE-014).
#[frb(sync)]
pub fn get_engine_snapshot() -> Result<BridgeSnapshot, BridgeError> {
    guard_sync(|| {
        let engine = EngineRuntime::global()?;
        let snap = engine.tokio_handle().block_on(engine.snapshot());
        Ok(snap.into())
    })
}

/// Deliberate panic entrypoint to verify CE-014 panic guard returns typed `BridgeError`.
#[frb]
#[allow(
    clippy::panic,
    reason = "spike CE-014 panic-guard verification entrypoint"
)]
pub async fn trigger_test_panic() -> Result<(), BridgeError> {
    guard_async(async move {
        panic!("simulated internal panic with secret_token=do_not_leak");
    })
    .await
}
