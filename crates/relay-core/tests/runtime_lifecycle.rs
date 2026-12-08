//! Integration tests for `EngineRuntime` lifecycle invariants:
//! CE-005 (single Tokio runtime), CE-006 (2 worker threads), CE-007 (tracked tasks),
//! CE-009 (lifecycle state machine), CE-010 (idempotent hot restart / restart with new URL),
//! CE-011/CE-012 (pause/resume transitions), CE-013 (bounded shutdown), TST-025.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use relay_core::{CoreError, EngineConfig, EngineRuntime, EngineState};
use std::{
    collections::HashSet,
    sync::{Arc, mpsc},
    time::{Duration, Instant},
};

fn config_with_url(server_url: &str, platform: &str, device_name: Option<&str>) -> EngineConfig {
    EngineConfig {
        server_url: server_url.into(),
        platform: platform.into(),
        device_name: device_name.map(str::to_owned),
    }
}

fn default_config() -> EngineConfig {
    config_with_url("http://127.0.0.1:8080", "android", Some("Relay Android"))
}

struct DropSignal(mpsc::Sender<()>);

impl Drop for DropSignal {
    fn drop(&mut self) {
        let _ = self.0.send(());
    }
}

/// CE-005 / CE-006: `start` twice reuses the single process-global 2-worker Tokio runtime.
fn ce005_single_runtime_and_two_workers() {
    let global = EngineRuntime::global().unwrap();
    assert_eq!(global.state().unwrap(), EngineState::Stopped);
    assert_eq!(global.pause(), Err(CoreError::InvalidState));
    assert_eq!(global.resume(), Err(CoreError::InvalidState));
    assert!(matches!(global.account(), Err(CoreError::InvalidState)));
    assert_eq!(global.device_info(), Err(CoreError::InvalidState));

    let first = EngineRuntime::start(default_config()).unwrap();
    let second = EngineRuntime::start(default_config()).unwrap();
    assert!(Arc::ptr_eq(&global, &first));
    assert!(Arc::ptr_eq(&first, &second));
    assert_eq!(first.state().unwrap(), EngineState::Offline);

    let (id_tx, id_rx) = mpsc::channel();
    for engine in [&first, &second] {
        let tx = id_tx.clone();
        engine.spawn(async move {
            assert_eq!(std::thread::current().name(), Some("relay-engine-worker"));
            tx.send(tokio::runtime::Handle::current().id()).unwrap();
        });
    }
    let first_rt_id = id_rx.recv_timeout(Duration::from_secs(1)).unwrap();
    let second_rt_id = id_rx.recv_timeout(Duration::from_secs(1)).unwrap();
    assert_eq!(first_rt_id, second_rt_id);

    // Run a 2-way async barrier and additional concurrent tasks to verify worker count <= 2.
    let barrier = Arc::new(tokio::sync::Barrier::new(2));
    let (worker_tx, worker_rx) = mpsc::channel();
    for idx in 0..8 {
        let barrier = barrier.clone();
        let tx = worker_tx.clone();
        first.spawn(async move {
            if idx < 2 {
                barrier.wait().await;
            } else {
                tokio::task::yield_now().await;
            }
            assert_eq!(std::thread::current().name(), Some("relay-engine-worker"));
            tx.send(std::thread::current().id()).unwrap();
        });
    }
    let mut worker_threads = HashSet::new();
    for _ in 0..8 {
        worker_threads.insert(worker_rx.recv_timeout(Duration::from_secs(1)).unwrap());
    }
    assert!(
        (1..=2).contains(&worker_threads.len()),
        "expected at most 2 relay-engine-worker threads, observed {}",
        worker_threads.len()
    );
}

/// CE-010: idempotent hot restart with same config; changing `server_url` requires shutdown first.
fn ce010_idempotent_start_hot_restart_and_restart_after_shutdown() {
    let engine = EngineRuntime::start(default_config()).unwrap();
    let initial_account = engine.account().unwrap();

    // Hot restart with identical config is a no-op and preserves active services.
    let reattached = EngineRuntime::start(default_config()).unwrap();
    assert!(Arc::ptr_eq(&engine, &reattached));
    assert!(Arc::ptr_eq(
        &initial_account,
        &reattached.account().unwrap()
    ));
    assert_eq!(engine.state().unwrap(), EngineState::Offline);

    // Changing server_url while active is rejected without mutating active config.
    let other_url_cfg = config_with_url("http://127.0.0.1:9090", "ios", None);
    assert!(matches!(
        EngineRuntime::start(other_url_cfg.clone()),
        Err(CoreError::InvalidState)
    ));
    assert_eq!(
        engine.device_info().unwrap(),
        ("android".into(), Some("Relay Android".into()))
    );

    // Hot restart while Paused is also idempotent and keeps Paused state.
    engine.pause().unwrap();
    assert_eq!(engine.state().unwrap(), EngineState::Paused);
    assert!(Arc::ptr_eq(
        &engine,
        &EngineRuntime::start(default_config()).unwrap()
    ));
    assert_eq!(engine.state().unwrap(), EngineState::Paused);

    engine.shutdown().unwrap();
    assert_eq!(engine.state().unwrap(), EngineState::Stopped);

    // Invalid inputs while Stopped fail cleanly without leaving Stopped.
    assert!(matches!(
        EngineRuntime::start(config_with_url("http://127.0.0.1:9090", "desktop", None)),
        Err(CoreError::InvalidInput)
    ));
    assert!(matches!(
        EngineRuntime::start(config_with_url("not-a-url", "ios", None)),
        Err(CoreError::InvalidInput)
    ));
    assert_eq!(engine.state().unwrap(), EngineState::Stopped);

    // After shutdown, starting with a different server_url succeeds on the same runtime.
    let restarted = EngineRuntime::start(other_url_cfg).unwrap();
    assert!(Arc::ptr_eq(&engine, &restarted));
    assert_eq!(restarted.state().unwrap(), EngineState::Offline);
    assert_eq!(restarted.device_info().unwrap(), ("ios".into(), None));
    assert!(!restarted.cancellation_token().unwrap().is_cancelled());
    let fresh_account = restarted.account().unwrap();
    assert!(!Arc::ptr_eq(&initial_account, &fresh_account));
}

/// CE-009 / CE-011 / CE-012: pause/resume state machine and post-shutdown typed errors.
fn pause_resume_transitions_and_post_shutdown_errors() {
    let engine = EngineRuntime::start(default_config()).unwrap();
    assert_eq!(engine.state().unwrap(), EngineState::Offline);

    // Resume when not paused -> InvalidState.
    assert_eq!(engine.resume(), Err(CoreError::InvalidState));

    // Offline -> Paused -> Offline -> Paused.
    engine.pause().unwrap();
    assert_eq!(engine.state().unwrap(), EngineState::Paused);
    assert_eq!(engine.pause(), Err(CoreError::InvalidState));
    assert!(engine.account().is_ok());

    engine.resume().unwrap();
    assert_eq!(engine.state().unwrap(), EngineState::Offline);
    assert_eq!(engine.resume(), Err(CoreError::InvalidState));

    // Shutdown directly from Paused transitions cleanly to Stopped.
    engine.pause().unwrap();
    assert_eq!(engine.state().unwrap(), EngineState::Paused);
    engine.shutdown().unwrap();
    assert_eq!(engine.state().unwrap(), EngineState::Stopped);

    // All lifecycle/service calls after shutdown return typed errors and never panic.
    assert_eq!(engine.pause(), Err(CoreError::InvalidState));
    assert_eq!(engine.resume(), Err(CoreError::InvalidState));
    assert!(matches!(engine.account(), Err(CoreError::InvalidState)));
    assert_eq!(engine.device_info(), Err(CoreError::InvalidState));

    // Repeated shutdown while Stopped is idempotent and never panics.
    engine.shutdown().unwrap();
    assert_eq!(engine.state().unwrap(), EngineState::Stopped);

    // Calling shutdown from a Tokio worker thread returns InvalidState instead of panicking.
    let restarted = EngineRuntime::start(default_config()).unwrap();
    let engine_in_task = restarted.clone();
    let (tx, rx) = mpsc::channel();
    restarted.spawn(async move {
        tx.send(engine_in_task.shutdown()).unwrap();
    });
    assert_eq!(
        rx.recv_timeout(Duration::from_secs(1)).unwrap(),
        Err(CoreError::InvalidState)
    );
    assert_eq!(restarted.state().unwrap(), EngineState::Offline);
    restarted.shutdown().unwrap();
}

/// CE-013: long task observing cancellation exits promptly during shutdown (< bound + margin).
fn ce013_shutdown_cancels_cooperative_task_within_bound() {
    let engine = EngineRuntime::start(default_config()).unwrap();
    let token = engine.cancellation_token().unwrap();
    let (started_tx, started_rx) = mpsc::channel();
    let (cancelled_tx, cancelled_rx) = mpsc::channel();

    let task = engine.spawn(async move {
        started_tx.send(()).unwrap();
        token.cancelled().await;
        cancelled_tx.send(()).unwrap();
    });
    started_rx.recv_timeout(Duration::from_secs(1)).unwrap();

    let t0 = Instant::now();
    engine.shutdown().unwrap();
    let elapsed = t0.elapsed();

    cancelled_rx.recv_timeout(Duration::from_secs(1)).unwrap();
    assert!(task.is_finished());
    assert!(
        elapsed < Duration::from_secs(2),
        "cooperative cancellation took too long: {elapsed:?}"
    );
    assert_eq!(engine.state().unwrap(), EngineState::Stopped);
    assert!(engine.cancellation_token().unwrap().is_cancelled());
}

/// CE-013: task ignoring cancellation is aborted after the 5s shutdown bound without hanging.
fn ce013_shutdown_aborts_task_ignoring_cancellation_within_bound() {
    const SHUTDOWN_BOUND: Duration = Duration::from_secs(5);
    const MARGIN: Duration = Duration::from_secs(2);

    let engine = EngineRuntime::start(default_config()).unwrap();
    let (started_tx, started_rx) = mpsc::channel();
    let (dropped_tx, dropped_rx) = mpsc::channel();

    let task = engine.spawn(async move {
        let _drop = DropSignal(dropped_tx);
        started_tx.send(()).unwrap();
        std::future::pending::<()>().await;
    });
    started_rx.recv_timeout(Duration::from_secs(1)).unwrap();

    let t0 = Instant::now();
    engine.shutdown().unwrap();
    let elapsed = t0.elapsed();

    dropped_rx.recv_timeout(Duration::from_secs(1)).unwrap();
    assert!(task.is_finished());
    assert!(
        elapsed >= SHUTDOWN_BOUND - Duration::from_millis(200),
        "shutdown returned before bounded drain window: {elapsed:?}"
    );
    assert!(
        elapsed < SHUTDOWN_BOUND + MARGIN,
        "shutdown hung past bounded timeout ({SHUTDOWN_BOUND:?} + {MARGIN:?}): {elapsed:?}"
    );
    assert_eq!(engine.state().unwrap(), EngineState::Stopped);
    assert_eq!(engine.pause(), Err(CoreError::InvalidState));
    assert_eq!(engine.resume(), Err(CoreError::InvalidState));
    assert!(matches!(engine.account(), Err(CoreError::InvalidState)));
}

#[test]
fn runtime_lifecycle_ce005_ce010_ce013_tst025() {
    ce005_single_runtime_and_two_workers();
    ce010_idempotent_start_hot_restart_and_restart_after_shutdown();
    // Ensure Stopped before the next sequential step.
    EngineRuntime::global().unwrap().shutdown().unwrap();

    pause_resume_transitions_and_post_shutdown_errors();
    ce013_shutdown_cancels_cooperative_task_within_bound();
    ce013_shutdown_aborts_task_ignoring_cancellation_within_bound();
}
