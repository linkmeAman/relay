#![allow(clippy::unwrap_used)]
use relay_core::{
    CoreError, EngineConfig, EngineRuntime, StoredSession, chat::sync_driver::SyncState,
};
use std::{
    io::{Read, Write},
    net::TcpListener,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
};

fn spawn_fake_auth_server() -> (String, Arc<AtomicUsize>, Arc<AtomicBool>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let addr = listener.local_addr().unwrap();
    let hits = Arc::new(AtomicUsize::new(0));
    let stop = Arc::new(AtomicBool::new(false));
    let hits_bg = hits.clone();
    let stop_bg = stop.clone();
    std::thread::spawn(move || {
        while !stop_bg.load(Ordering::Relaxed) {
            let Ok((mut stream, _)) = listener.accept() else {
                std::thread::sleep(std::time::Duration::from_millis(5));
                continue;
            };
            let _ = stream.set_nonblocking(false);
            hits_bg.fetch_add(1, Ordering::SeqCst);
            let mut buf = [0u8; 4096];
            let n = stream.read(&mut buf).unwrap_or(0);
            let req = String::from_utf8_lossy(&buf[..n]);
            let first_line = req.lines().next().unwrap_or("");
            let body = if first_line.starts_with("POST /v1/auth/refresh ") {
                r#"{"access_token":"access-1","refresh_token":"refresh-2","access_expires_at":"2099-01-01T00:00:00Z"}"#
            } else if first_line.starts_with("GET /v1/me ") {
                r#"{"user_id":"00000000-0000-0000-0000-000000000001","handle":"alice","email":"alice@example.test","email_verified_at":"2026-12-08T00:00:00Z","created_at":"2026-12-08T00:00:00Z"}"#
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
    (format!("http://{addr}"), hits, stop)
}

fn account_me_cached_reads_store_without_starting_driver() {
    let (server_url, hits, stop) = spawn_fake_auth_server();
    let dir = tempfile::tempdir().unwrap();
    let stored = StoredSession {
        user_id: "00000000-0000-0000-0000-000000000001".parse().unwrap(),
        device_id: "00000000-0000-0000-0000-000000000002".parse().unwrap(),
        session_id: "00000000-0000-0000-0000-000000000003".parse().unwrap(),
        refresh_token: "refresh-1".into(),
    };

    // Phase 1: fetch and persist /me, then shut down.
    let engine = EngineRuntime::start(EngineConfig {
        server_url: server_url.clone(),
        platform: "android".into(),
        device_name: None,
    })
    .unwrap();
    let runner = engine.clone();
    let data_dir = dir.path().to_path_buf();
    let session = stored.clone();
    let (done, completion) = std::sync::mpsc::channel();
    engine.spawn(async move {
        runner.chat_configure(data_dir, vec![1; 32]).await.unwrap();
        runner.account().unwrap().restore(session).await.unwrap();
        let me = runner.account_me().await.unwrap();
        assert_eq!(me.handle, "alice");
        done.send(()).unwrap();
    });
    completion
        .recv_timeout(std::time::Duration::from_secs(5))
        .unwrap();
    engine.shutdown().unwrap();

    // Phase 2: restart, restore session, and verify account_me_cached stays offline/driverless.
    let engine = EngineRuntime::start(EngineConfig {
        server_url,
        platform: "android".into(),
        device_name: None,
    })
    .unwrap();
    let runner = engine.clone();
    let data_dir = dir.path().to_path_buf();
    let (done, completion) = std::sync::mpsc::channel();
    engine.spawn(async move {
        runner.chat_configure(data_dir, vec![1; 32]).await.unwrap();
        runner.account().unwrap().restore(stored).await.unwrap();
        hits.store(0, Ordering::SeqCst);
        let state_rx = runner.chat_state();
        assert_eq!(*state_rx.borrow(), SyncState::SignedOut);

        let cached = runner.account_me_cached().await.unwrap().unwrap();
        assert_eq!(cached.handle, "alice");
        assert_eq!(cached.email, "alice@example.test");
        assert_eq!(*state_rx.borrow(), SyncState::SignedOut);
        assert_eq!(hits.load(Ordering::SeqCst), 0);

        // Contrast with chat(), which explicitly starts the sync driver.
        runner.chat().await.unwrap();
        assert_ne!(*state_rx.borrow(), SyncState::SignedOut);
        done.send(()).unwrap();
    });
    completion
        .recv_timeout(std::time::Duration::from_secs(5))
        .unwrap();
    engine.shutdown().unwrap();
    stop.store(true, Ordering::Relaxed);
}

#[test]
fn runtime_requires_configuration_and_sign_in_and_clears_on_shutdown() {
    let engine = EngineRuntime::start(EngineConfig {
        server_url: "http://127.0.0.1:8080".into(),
        platform: "android".into(),
        device_name: None,
    })
    .unwrap();
    let dir = tempfile::tempdir().unwrap();
    let runner = engine.clone();
    let (done, completion) = std::sync::mpsc::channel();
    engine.spawn(async move {
        assert!(matches!(
            runner.chat().await,
            Err(CoreError::ChatNotConfigured)
        ));
        assert_eq!(
            runner
                .chat_configure(dir.path().to_path_buf(), vec![1; 31])
                .await,
            Err(CoreError::InvalidInput)
        );
        runner
            .chat_configure(dir.path().to_path_buf(), vec![1; 32])
            .await
            .unwrap();
        assert!(matches!(runner.chat().await, Err(CoreError::NotSignedIn)));
        assert_eq!(runner.account_me_cached().await.unwrap(), None);
        done.send(()).unwrap();
    });
    completion
        .recv_timeout(std::time::Duration::from_secs(5))
        .unwrap();
    engine.shutdown().unwrap();
    let engine = EngineRuntime::start(EngineConfig {
        server_url: "http://127.0.0.1:8080".into(),
        platform: "android".into(),
        device_name: None,
    })
    .unwrap();
    let runner = engine.clone();
    let (done, completion) = std::sync::mpsc::channel();
    engine.spawn(async move {
        assert!(matches!(
            runner.chat().await,
            Err(CoreError::ChatNotConfigured)
        ));
        done.send(()).unwrap();
    });
    completion
        .recv_timeout(std::time::Duration::from_secs(5))
        .unwrap();
    engine.shutdown().unwrap();
    account_me_cached_reads_store_without_starting_driver();
}
