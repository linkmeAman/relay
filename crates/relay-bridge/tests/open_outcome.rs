//! Integration tests for `chat_open_outcome` across `relay-bridge` and `relay-core`.
#![allow(clippy::unwrap_used)]

use relay_bridge::api::{
    account::account_me_cached,
    chat::{ChatOpenOutcome, chat_configure, chat_open_outcome},
};
use relay_core::{EngineConfig, EngineRuntime, StoredSession};
use std::{
    io::{Read, Write},
    net::TcpListener,
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

struct TempDir(PathBuf);

impl TempDir {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!("relay-bridge-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).unwrap();
        Self(path)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn spawn_fake_auth_server() -> (String, Arc<AtomicBool>, std::thread::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let addr = listener.local_addr().unwrap();
    let stop = Arc::new(AtomicBool::new(false));
    let stop_bg = stop.clone();
    let handle = std::thread::spawn(move || {
        while !stop_bg.load(Ordering::Relaxed) {
            let Ok((mut stream, _)) = listener.accept() else {
                std::thread::sleep(std::time::Duration::from_millis(5));
                continue;
            };
            let _ = stream.set_nonblocking(false);
            let mut buf = [0u8; 4096];
            let n = stream.read(&mut buf).unwrap_or(0);
            let req = String::from_utf8_lossy(&buf[..n]);
            let first_line = req.lines().next().unwrap_or("");
            let body = if first_line.starts_with("POST /v1/auth/refresh ") {
                r#"{"access_token":"access-1","refresh_token":"refresh-2","access_expires_at":"2099-01-01T00:00:00Z"}"#
            } else {
                let resp =
                    "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
                let _ = stream.write_all(resp.as_bytes());
                continue;
            };
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            let _ = stream.write_all(resp.as_bytes());
        }
    });
    (format!("http://{addr}"), stop, handle)
}

#[test]
fn chat_open_outcome_requires_configuration_and_reads_healthy_store() {
    let (server_url, stop, server_thread) = spawn_fake_auth_server();
    let dir = TempDir::new("open-outcome");
    let engine = EngineRuntime::start(EngineConfig {
        server_url,
        platform: "android".into(),
        device_name: None,
    })
    .unwrap();
    let runner = engine.clone();
    let data_dir = dir.0.to_string_lossy().into_owned();
    let (done, completion) = std::sync::mpsc::channel();
    engine.spawn(async move {
        assert_eq!(
            chat_open_outcome().await.unwrap_err().code,
            "chat_not_configured"
        );
        assert_eq!(
            account_me_cached().await.err().unwrap().code,
            "chat_not_configured"
        );
        chat_configure(data_dir, vec![9; 32]).await.unwrap();
        assert_eq!(chat_open_outcome().await.unwrap_err().code, "not_signed_in");
        assert!(account_me_cached().await.unwrap().is_none());
        runner
            .account()
            .unwrap()
            .restore(StoredSession {
                user_id: "00000000-0000-0000-0000-000000000001".parse().unwrap(),
                device_id: "00000000-0000-0000-0000-000000000002".parse().unwrap(),
                session_id: "00000000-0000-0000-0000-000000000003".parse().unwrap(),
                refresh_token: "refresh-1".into(),
            })
            .await
            .unwrap();
        assert_eq!(
            chat_open_outcome().await.unwrap(),
            ChatOpenOutcome {
                recovered: false,
                pending_restored: 0,
                pending_lost: 0,
            }
        );
        done.send(()).unwrap();
    });
    completion
        .recv_timeout(std::time::Duration::from_secs(5))
        .unwrap();
    engine.shutdown().unwrap();
    stop.store(true, Ordering::Relaxed);
    server_thread.join().unwrap();
}
