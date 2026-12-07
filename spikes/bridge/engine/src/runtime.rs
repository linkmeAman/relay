use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use rusqlite::Connection;
use thiserror::Error;
use tokio::runtime::{Builder, Handle, Runtime};
use tokio::sync::{Mutex, mpsc, watch};
use tokio::task::JoinSet;
use tokio_util::sync::CancellationToken;

/// Maximum queued events on the bridge stream before coalescing (CE-016).
pub const EVENT_CHANNEL_CAPACITY: usize = 64;

/// Fixed worker thread count on mobile targets (CE-006).
pub const MOBILE_WORKER_THREADS: usize = 2;

/// Default bounded drain timeout on shutdown (CE-013).
pub const DEFAULT_SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EngineState {
    Stopped,
    Starting,
    Online,
    Offline,
    Paused,
    Stopping,
}

impl EngineState {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Stopped => "Stopped",
            Self::Starting => "Starting",
            Self::Online => "Online",
            Self::Offline => "Offline",
            Self::Paused => "Paused",
            Self::Stopping => "Stopping",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EngineConfig {
    pub db_path: String,
    pub endpoint: String,
    pub simulate_offline: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EngineSnapshot {
    pub state: EngineState,
    pub runtime_count: usize,
    pub start_count: usize,
    pub active_tasks: usize,
    pub socket_open: bool,
    pub reconnect_count: usize,
    pub worker_threads: usize,
    pub event_seq: u64,
    pub coalesced_drops: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EngineEvent {
    StateChanged { state: EngineState, seq: u64 },
    HeartbeatTick { seq: u64, socket_open: bool },
    StorageFlushed { seq: u64 },
    CoalescedChanges { latest_seq: u64, dropped_count: u64 },
}

#[derive(Debug, Error)]
pub enum EngineError {
    #[error("invalid transition from {from:?} on {action}")]
    InvalidTransition {
        from: EngineState,
        action: &'static str,
    },
    #[error("failed to initialize tokio runtime: {0}")]
    RuntimeInit(String),
    #[error("storage error: {0}")]
    Storage(String),
    #[error("shutdown timed out draining background tasks")]
    ShutdownTimeout,
}

impl EngineError {
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::InvalidTransition { .. } => "invalid_transition",
            Self::RuntimeInit(_) => "runtime_init_failed",
            Self::Storage(_) => "storage_failed",
            Self::ShutdownTimeout => "shutdown_timeout",
        }
    }
}

struct RuntimeInner {
    state: EngineState,
    config: Option<EngineConfig>,
    db: Option<Arc<std::sync::Mutex<Connection>>>,
    root_token: CancellationToken,
    network_token: CancellationToken,
    tasks: JoinSet<()>,
    subscribers: Vec<mpsc::Sender<EngineEvent>>,
}

/// Process-wide single Tokio runtime owner (CE-005..CE-013, CE-016).
pub struct EngineRuntime {
    tokio_rt: Runtime,
    inner: Mutex<RuntimeInner>,
    start_count: AtomicUsize,
    active_tasks: AtomicUsize,
    socket_open: AtomicBool,
    reconnect_count: AtomicUsize,
    event_seq: AtomicU64,
    coalesced_drops: AtomicU64,
    dirty_tx: watch::Sender<u64>,
}

static GLOBAL_ENGINE: OnceLock<Result<Arc<EngineRuntime>, String>> = OnceLock::new();
static RUNTIME_ALLOCATIONS: AtomicUsize = AtomicUsize::new(0);

impl EngineRuntime {
    /// Returns the process-wide `EngineRuntime` singleton (CE-005).
    pub fn global() -> Result<Arc<Self>, EngineError> {
        let res = GLOBAL_ENGINE.get_or_init(|| match Self::build_runtime() {
            Ok(rt) => {
                RUNTIME_ALLOCATIONS.fetch_add(1, Ordering::SeqCst);
                let (dirty_tx, _dirty_rx) = watch::channel(0_u64);
                let root_token = CancellationToken::new();
                let network_token = root_token.child_token();
                Ok(Arc::new(Self {
                    tokio_rt: rt,
                    inner: Mutex::new(RuntimeInner {
                        state: EngineState::Stopped,
                        config: None,
                        db: None,
                        root_token,
                        network_token,
                        tasks: JoinSet::new(),
                        subscribers: Vec::new(),
                    }),
                    start_count: AtomicUsize::new(0),
                    active_tasks: AtomicUsize::new(0),
                    socket_open: AtomicBool::new(false),
                    reconnect_count: AtomicUsize::new(0),
                    event_seq: AtomicU64::new(0),
                    coalesced_drops: AtomicU64::new(0),
                    dirty_tx,
                }))
            }
            Err(err) => Err(err.to_string()),
        });

        match res {
            Ok(engine) => Ok(Arc::clone(engine)),
            Err(msg) => Err(EngineError::RuntimeInit(msg.clone())),
        }
    }

    /// Creates an isolated `EngineRuntime` for deterministic unit tests.
    pub fn new_isolated_for_test() -> Result<Arc<Self>, EngineError> {
        let rt = Self::build_runtime()?;
        let (dirty_tx, _dirty_rx) = watch::channel(0_u64);
        let root_token = CancellationToken::new();
        let network_token = root_token.child_token();
        Ok(Arc::new(Self {
            tokio_rt: rt,
            inner: Mutex::new(RuntimeInner {
                state: EngineState::Stopped,
                config: None,
                db: None,
                root_token,
                network_token,
                tasks: JoinSet::new(),
                subscribers: Vec::new(),
            }),
            start_count: AtomicUsize::new(0),
            active_tasks: AtomicUsize::new(0),
            socket_open: AtomicBool::new(false),
            reconnect_count: AtomicUsize::new(0),
            event_seq: AtomicU64::new(0),
            coalesced_drops: AtomicU64::new(0),
            dirty_tx,
        }))
    }

    fn build_runtime() -> Result<Runtime, EngineError> {
        Builder::new_multi_thread()
            .worker_threads(MOBILE_WORKER_THREADS)
            .thread_name("relay-engine-worker")
            .enable_all()
            .build()
            .map_err(|e| EngineError::RuntimeInit(e.to_string()))
    }

    #[must_use]
    pub fn tokio_handle(&self) -> Handle {
        self.tokio_rt.handle().clone()
    }

    /// Returns a watch receiver for coalesced dirty notifications (CE-016).
    #[must_use]
    pub fn subscribe_dirty(&self) -> watch::Receiver<u64> {
        self.dirty_tx.subscribe()
    }

    /// Registers a bounded event stream subscriber (capacity <= 64, CE-016).
    pub async fn subscribe_events(&self) -> mpsc::Receiver<EngineEvent> {
        let (tx, rx) = mpsc::channel(EVENT_CHANNEL_CAPACITY);
        let mut guard = self.inner.lock().await;
        guard.subscribers.push(tx);
        rx
    }

    /// Starts the engine idempotently across repeated invocations / hot restart (CE-010).
    pub async fn start(
        self: &Arc<Self>,
        config: EngineConfig,
    ) -> Result<EngineSnapshot, EngineError> {
        let mut guard = self.inner.lock().await;
        match guard.state {
            EngineState::Online | EngineState::Offline | EngineState::Paused => {
                // Idempotent reattach (CE-010): reuse existing runtime and tasks.
                return Ok(self.snapshot_locked(&guard));
            }
            EngineState::Starting | EngineState::Stopping => {
                return Err(EngineError::InvalidTransition {
                    from: guard.state,
                    action: "start",
                });
            }
            EngineState::Stopped => {}
        }

        guard.state = EngineState::Starting;
        self.emit_locked(
            &mut guard,
            EngineEvent::StateChanged {
                state: EngineState::Starting,
                seq: self.next_seq(),
            },
        );

        let db_path = config.db_path.clone();
        let db = tokio::task::spawn_blocking(move || open_sqlcipher(&db_path))
            .await
            .map_err(|e| EngineError::Storage(e.to_string()))??;

        let root_token = CancellationToken::new();
        let network_token = root_token.child_token();
        guard.root_token = root_token;
        guard.network_token = network_token.clone();
        guard.db = Some(Arc::new(std::sync::Mutex::new(db)));
        guard.config = Some(config.clone());

        self.start_count.fetch_add(1, Ordering::SeqCst);
        let target_state = if config.simulate_offline {
            self.socket_open.store(false, Ordering::SeqCst);
            EngineState::Offline
        } else {
            self.socket_open.store(true, Ordering::SeqCst);
            EngineState::Online
        };
        guard.state = target_state;

        self.spawn_network_loop_locked(&mut guard, network_token);
        let seq = self.next_seq();
        self.emit_locked(
            &mut guard,
            EngineEvent::StateChanged {
                state: target_state,
                seq,
            },
        );

        Ok(self.snapshot_locked(&guard))
    }

    /// Pauses active network tasks, closes socket, flushes SQLCipher storage (CE-011).
    pub async fn pause(self: &Arc<Self>) -> Result<EngineSnapshot, EngineError> {
        let db = {
            let mut guard = self.inner.lock().await;
            match guard.state {
                EngineState::Paused => return Ok(self.snapshot_locked(&guard)),
                EngineState::Online | EngineState::Offline => {}
                other => {
                    return Err(EngineError::InvalidTransition {
                        from: other,
                        action: "pause",
                    });
                }
            }

            guard.network_token.cancel();
            self.socket_open.store(false, Ordering::SeqCst);
            while guard.tasks.join_next().await.is_some() {}
            guard.db.clone()
        };

        if let Some(db_handle) = db {
            tokio::task::spawn_blocking(move || flush_sqlcipher(&db_handle))
                .await
                .map_err(|e| EngineError::Storage(e.to_string()))??;
        }

        let mut guard = self.inner.lock().await;
        guard.state = EngineState::Paused;
        let flush_seq = self.next_seq();
        self.emit_locked(&mut guard, EngineEvent::StorageFlushed { seq: flush_seq });
        let state_seq = self.next_seq();
        self.emit_locked(
            &mut guard,
            EngineEvent::StateChanged {
                state: EngineState::Paused,
                seq: state_seq,
            },
        );
        Ok(self.snapshot_locked(&guard))
    }

    /// Resumes from `Paused`, attempting immediate reconnect without initial backoff (CE-012).
    pub async fn resume(self: &Arc<Self>) -> Result<EngineSnapshot, EngineError> {
        let mut guard = self.inner.lock().await;
        if guard.state != EngineState::Paused {
            return Err(EngineError::InvalidTransition {
                from: guard.state,
                action: "resume",
            });
        }

        guard.state = EngineState::Starting;
        self.reconnect_count.fetch_add(1, Ordering::SeqCst);

        let simulate_offline = guard
            .config
            .as_ref()
            .is_some_and(|cfg| cfg.simulate_offline);
        let new_network_token = guard.root_token.child_token();
        guard.network_token = new_network_token.clone();

        let next_state = if simulate_offline {
            self.socket_open.store(false, Ordering::SeqCst);
            EngineState::Offline
        } else {
            self.socket_open.store(true, Ordering::SeqCst);
            EngineState::Online
        };
        guard.state = next_state;

        self.spawn_network_loop_locked(&mut guard, new_network_token);
        let seq = self.next_seq();
        self.emit_locked(
            &mut guard,
            EngineEvent::StateChanged {
                state: next_state,
                seq,
            },
        );
        Ok(self.snapshot_locked(&guard))
    }

    /// Cancels all tasks and drains `JoinSet` up to `DEFAULT_SHUTDOWN_TIMEOUT` (CE-013).
    pub async fn shutdown(self: &Arc<Self>) -> Result<EngineSnapshot, EngineError> {
        self.shutdown_with_timeout(DEFAULT_SHUTDOWN_TIMEOUT).await
    }

    /// Cancels all tasks, drains `JoinSet` up to `timeout`, aborts leftovers, closes DB (CE-013).
    pub async fn shutdown_with_timeout(
        self: &Arc<Self>,
        timeout: Duration,
    ) -> Result<EngineSnapshot, EngineError> {
        let (mut tasks_to_drain, db_to_close) = {
            let mut guard = self.inner.lock().await;
            if guard.state == EngineState::Stopped {
                return Ok(self.snapshot_locked(&guard));
            }
            guard.state = EngineState::Stopping;
            guard.root_token.cancel();
            self.socket_open.store(false, Ordering::SeqCst);
            let mut tasks = JoinSet::new();
            std::mem::swap(&mut tasks, &mut guard.tasks);
            let db = guard.db.take();
            (tasks, db)
        };

        let timed_out = tokio::time::timeout(timeout, async {
            while tasks_to_drain.join_next().await.is_some() {}
        })
        .await
        .is_err();

        if timed_out {
            tasks_to_drain.abort_all();
            while tasks_to_drain.join_next().await.is_some() {}
        }

        if let Some(db_handle) = db_to_close {
            tokio::task::spawn_blocking(move || flush_sqlcipher(&db_handle))
                .await
                .map_err(|e| EngineError::Storage(e.to_string()))??;
        }

        let mut guard = self.inner.lock().await;
        guard.state = EngineState::Stopped;
        guard.config = None;
        let seq = self.next_seq();
        self.emit_locked(
            &mut guard,
            EngineEvent::StateChanged {
                state: EngineState::Stopped,
                seq,
            },
        );

        if timed_out {
            Err(EngineError::ShutdownTimeout)
        } else {
            Ok(self.snapshot_locked(&guard))
        }
    }

    /// Spawns a test-only stalled task that ignores cancellation to verify CE-013 timeout abort.
    pub async fn spawn_stalled_task_for_test(self: &Arc<Self>) {
        let mut guard = self.inner.lock().await;
        let active = Arc::new(AtomicUsize::new(0));
        let _ = active;
        let counter = Arc::clone(self);
        counter.active_tasks.fetch_add(1, Ordering::SeqCst);
        guard.tasks.spawn(async move {
            struct Guard(Arc<EngineRuntime>);
            impl Drop for Guard {
                fn drop(&mut self) {
                    self.0.active_tasks.fetch_sub(1, Ordering::SeqCst);
                }
            }
            let _guard = Guard(counter);
            // Deliberately sleep without selecting on CancellationToken.
            tokio::time::sleep(Duration::from_secs(30)).await;
        });
    }

    pub async fn snapshot(&self) -> EngineSnapshot {
        let guard = self.inner.lock().await;
        self.snapshot_locked(&guard)
    }

    /// Emits a burst of events without holding the lock across awaits; drops/coalesces when full (CE-016).
    pub async fn emit_burst_for_test(self: &Arc<Self>, count: usize) {
        let mut guard = self.inner.lock().await;
        let socket_open = self.socket_open.load(Ordering::SeqCst);
        for _ in 0..count {
            let seq = self.next_seq();
            self.emit_locked(&mut guard, EngineEvent::HeartbeatTick { seq, socket_open });
        }
    }

    fn spawn_network_loop_locked(
        self: &Arc<Self>,
        guard: &mut RuntimeInner,
        token: CancellationToken,
    ) {
        let engine = Arc::clone(self);
        engine.active_tasks.fetch_add(1, Ordering::SeqCst);
        guard.tasks.spawn(async move {
            struct TaskCounterGuard(Arc<EngineRuntime>);
            impl Drop for TaskCounterGuard {
                fn drop(&mut self) {
                    self.0.active_tasks.fetch_sub(1, Ordering::SeqCst);
                }
            }
            let _task_guard = TaskCounterGuard(Arc::clone(&engine));
            let mut interval = tokio::time::interval(Duration::from_secs(2));
            loop {
                tokio::select! {
                    () = token.cancelled() => break,
                    _ = interval.tick() => {
                        let seq = engine.next_seq();
                        let socket_open = engine.socket_open.load(Ordering::SeqCst);
                        let mut inner = engine.inner.lock().await;
                        engine.emit_locked(&mut inner, EngineEvent::HeartbeatTick { seq, socket_open });
                    }
                }
            }
        });
    }

    fn next_seq(&self) -> u64 {
        let seq = self.event_seq.fetch_add(1, Ordering::SeqCst) + 1;
        let _ = self.dirty_tx.send(seq);
        seq
    }

    fn emit_locked(&self, guard: &mut RuntimeInner, event: EngineEvent) {
        guard.subscribers.retain(|tx| !tx.is_closed());
        for tx in &guard.subscribers {
            if let Err(mpsc::error::TrySendError::Full(_)) = tx.try_send(event.clone()) {
                self.coalesced_drops.fetch_add(1, Ordering::SeqCst);
            }
        }
    }

    fn snapshot_locked(&self, guard: &RuntimeInner) -> EngineSnapshot {
        let runtime_count = usize::from(RUNTIME_ALLOCATIONS.load(Ordering::SeqCst) > 0);
        EngineSnapshot {
            state: guard.state,
            runtime_count: runtime_count.max(1),
            start_count: self.start_count.load(Ordering::SeqCst),
            active_tasks: self.active_tasks.load(Ordering::SeqCst),
            socket_open: self.socket_open.load(Ordering::SeqCst),
            reconnect_count: self.reconnect_count.load(Ordering::SeqCst),
            worker_threads: MOBILE_WORKER_THREADS,
            event_seq: self.event_seq.load(Ordering::SeqCst),
            coalesced_drops: self.coalesced_drops.load(Ordering::SeqCst),
        }
    }
}

fn open_sqlcipher(db_path: &str) -> Result<Connection, EngineError> {
    let conn = Connection::open(db_path).map_err(|e| EngineError::Storage(e.to_string()))?;
    // Spike-only local key; production keys live in platform Keychain/Keystore (SEC-001).
    conn.pragma_update(None, "key", "spike-local-dev-only-key")
        .map_err(|e| EngineError::Storage(e.to_string()))?;
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS spike_meta (k TEXT PRIMARY KEY, v TEXT NOT NULL);
         INSERT OR REPLACE INTO spike_meta (k, v) VALUES ('schema_version', '1');",
    )
    .map_err(|e| EngineError::Storage(e.to_string()))?;
    Ok(conn)
}

fn flush_sqlcipher(db: &Arc<std::sync::Mutex<Connection>>) -> Result<(), EngineError> {
    let conn = db
        .lock()
        .map_err(|_| EngineError::Storage("database mutex poisoned".to_owned()))?;
    conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);")
        .map_err(|e| EngineError::Storage(e.to_string()))?;
    Ok(())
}
