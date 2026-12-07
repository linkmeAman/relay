use std::time::Duration;

use relay_bridge_spike::api::{
    BridgeConfig, BridgeError, pause_engine, resume_engine, shutdown_engine, start_engine,
    trigger_test_panic,
};
use relay_bridge_spike::runtime::{
    EVENT_CHANNEL_CAPACITY, EngineConfig, EngineError, EngineRuntime, EngineState,
};

#[test]
fn start_is_idempotent_single_runtime_and_pause_resume_shutdown_work() {
    let engine = EngineRuntime::global().expect("global engine");
    engine.tokio_handle().block_on(async {
        let cfg = BridgeConfig {
            db_path: ":memory:".to_owned(),
            endpoint: "wss://relay.local/v1/ws".to_owned(),
            simulate_offline: false,
        };

        let s1 = start_engine(cfg.clone())
            .await
            .expect("first start succeeds");
        assert_eq!(s1.state, "Online");
        assert_eq!(s1.runtime_count, 1);
        assert_eq!(s1.worker_threads, 2);
        assert_eq!(s1.start_count, 1);
        assert!(s1.socket_open);
        assert_eq!(s1.active_tasks, 1);

        // Hot-restart re-invocation must reuse the single runtime and not duplicate tasks.
        let s2 = start_engine(cfg).await.expect("second start reattaches");
        assert_eq!(s2.state, "Online");
        assert_eq!(s2.runtime_count, 1);
        assert_eq!(s2.start_count, 1);
        assert_eq!(s2.active_tasks, 1);

        let paused = pause_engine().await.expect("pause succeeds");
        assert_eq!(paused.state, "Paused");
        assert!(!paused.socket_open);
        assert_eq!(paused.active_tasks, 0);

        let resumed = resume_engine().await.expect("resume succeeds");
        assert_eq!(resumed.state, "Online");
        assert!(resumed.socket_open);
        assert_eq!(resumed.reconnect_count, 1);
        assert_eq!(resumed.active_tasks, 1);

        let stopped = shutdown_engine().await.expect("shutdown succeeds");
        assert_eq!(stopped.state, "Stopped");
        assert!(!stopped.socket_open);
        assert_eq!(stopped.active_tasks, 0);
    });
}

#[test]
fn panic_inside_bridge_entrypoint_returns_typed_error() {
    let engine = EngineRuntime::global().expect("global engine");
    engine.tokio_handle().block_on(async {
        let err = trigger_test_panic()
            .await
            .expect_err("panic must map to BridgeError");
        match err {
            BridgeError::InternalPanic { code, message } => {
                assert_eq!(code, "internal_panic");
                assert!(!message.contains("do_not_leak"));
            }
            other => panic!("expected InternalPanic, got {other:?}"),
        }
    });
}

#[test]
fn bounded_stream_drops_and_coalesces_under_burst() {
    let engine = EngineRuntime::new_isolated_for_test().expect("isolated engine");
    engine.tokio_handle().block_on(async {
        let cfg = EngineConfig {
            db_path: ":memory:".to_owned(),
            endpoint: "wss://relay.local/v1/ws".to_owned(),
            simulate_offline: false,
        };
        engine.start(cfg).await.expect("start");

        let mut rx = engine.subscribe_events().await;
        let dirty = engine.subscribe_dirty();
        let burst = EVENT_CHANNEL_CAPACITY + 25;
        engine.emit_burst_for_test(burst).await;

        let snap = engine.snapshot().await;
        assert!(snap.coalesced_drops >= 25);
        assert!(*dirty.borrow() >= burst as u64);
        assert!(dirty.has_changed().is_ok());

        let mut received = 0usize;
        while rx.try_recv().is_ok() {
            received += 1;
        }
        assert_eq!(received, EVENT_CHANNEL_CAPACITY);
        engine.shutdown().await.expect("shutdown");
    });
}

#[test]
fn shutdown_timeout_aborts_stalled_tasks_and_transitions_stopped() {
    let engine = EngineRuntime::new_isolated_for_test().expect("isolated engine");
    engine.tokio_handle().block_on(async {
        let cfg = EngineConfig {
            db_path: ":memory:".to_owned(),
            endpoint: "wss://relay.local/v1/ws".to_owned(),
            simulate_offline: false,
        };
        engine.start(cfg).await.expect("start");
        engine.spawn_stalled_task_for_test().await;

        let err = engine
            .shutdown_with_timeout(Duration::from_millis(40))
            .await
            .expect_err("stalled task should trigger timeout");
        assert!(matches!(err, EngineError::ShutdownTimeout));

        let snap = engine.snapshot().await;
        assert_eq!(snap.state, EngineState::Stopped);
        assert_eq!(snap.active_tasks, 0);
    });
}

#[test]
fn invalid_state_transitions_are_rejected_with_typed_error() {
    let engine = EngineRuntime::new_isolated_for_test().expect("isolated engine");
    engine.tokio_handle().block_on(async {
        let err = engine
            .pause()
            .await
            .expect_err("pause from Stopped must fail");
        assert!(matches!(
            err,
            EngineError::InvalidTransition {
                from: EngineState::Stopped,
                action: "pause"
            }
        ));

        let err = engine
            .resume()
            .await
            .expect_err("resume from Stopped must fail");
        assert!(matches!(
            err,
            EngineError::InvalidTransition {
                from: EngineState::Stopped,
                action: "resume"
            }
        ));
    });
}
