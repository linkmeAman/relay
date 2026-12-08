#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
use relay_core::{CoreError, EngineConfig, EngineRuntime, EngineState};
use std::{sync::Arc, time::Duration};

fn config() -> EngineConfig {
    EngineConfig {
        server_url: "http://127.0.0.1:8080".into(),
        platform: "android".into(),
        device_name: Some("Relay Android".into()),
    }
}

#[test]
fn single_runtime_idempotent_start_lifecycle_and_shutdown_drains() {
    let engine = EngineRuntime::start(config()).unwrap();
    assert!(Arc::ptr_eq(
        &engine,
        &EngineRuntime::start(config()).unwrap()
    ));
    assert_eq!(engine.state().unwrap(), EngineState::Offline);
    assert_eq!(engine.resume(), Err(CoreError::InvalidState));
    let first_listener = engine.replace_session_listener().unwrap();
    let second_listener = engine.replace_session_listener().unwrap();
    assert!(first_listener.is_cancelled());
    assert!(!second_listener.is_cancelled());
    engine.pause().unwrap();
    assert_eq!(engine.state().unwrap(), EngineState::Paused);
    assert_eq!(engine.pause(), Err(CoreError::InvalidState));
    assert!(Arc::ptr_eq(
        &engine,
        &EngineRuntime::start(config()).unwrap()
    ));
    engine.resume().unwrap();
    assert_eq!(engine.state().unwrap(), EngineState::Offline);
    let token = engine.cancellation_token().unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    engine.spawn(async move {
        assert_eq!(std::thread::current().name(), Some("relay-engine-worker"));
        token.cancelled().await;
        tx.send(()).unwrap();
    });
    engine.shutdown().unwrap();
    assert!(second_listener.is_cancelled());
    rx.recv_timeout(Duration::from_secs(1)).unwrap();
    assert_eq!(engine.state().unwrap(), EngineState::Stopped);
    assert_eq!(engine.pause(), Err(CoreError::InvalidState));
    let mut changed = config();
    changed.server_url = "invalid".into();
    assert!(matches!(
        EngineRuntime::start(changed),
        Err(CoreError::InvalidInput)
    ));
    assert_eq!(engine.state().unwrap(), EngineState::Stopped);
    let restarted = EngineRuntime::start(config()).unwrap();
    assert!(Arc::ptr_eq(&engine, &restarted));
    assert!(!engine.cancellation_token().unwrap().is_cancelled());
    engine.shutdown().unwrap();
}
