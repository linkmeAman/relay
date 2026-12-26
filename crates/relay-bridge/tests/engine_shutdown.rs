//! Integration tests for `engine_begin_shutdown` and `engine_shutdown_status`.
#![allow(clippy::unwrap_used)]

use relay_bridge::api::engine::{
    EngineConfig, ShutdownStatus, engine_begin_shutdown, engine_shutdown_status, engine_start,
};
use std::time::{Duration, Instant};

fn test_config(url: &str) -> EngineConfig {
    EngineConfig {
        server_url: url.into(),
        platform: "android".into(),
        device_name: Some("Relay Android".into()),
    }
}

#[test]
fn bridge_begin_shutdown_and_status_allow_restart_after_done() {
    assert_eq!(engine_shutdown_status().unwrap(), ShutdownStatus::None);
    engine_start(test_config("http://127.0.0.1:8080")).unwrap();

    engine_begin_shutdown().unwrap();
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let status = engine_shutdown_status().unwrap();
        if status == ShutdownStatus::Done {
            break;
        }
        assert_eq!(status, ShutdownStatus::Running);
        assert!(
            Instant::now() < deadline,
            "shutdown did not finish within 30s"
        );
        std::thread::yield_now();
    }

    engine_start(test_config("http://127.0.0.1:9090")).unwrap();
    assert_eq!(engine_shutdown_status().unwrap(), ShutdownStatus::None);
}
