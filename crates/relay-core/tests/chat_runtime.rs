#![allow(clippy::unwrap_used)]
// The CLI's controlled HTTP/WebSocket peer, reused here to send close `4012` (ADR-040).
#[path = "../../../apps/cli/tests/support/ws.rs"]
mod ws_support;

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
    replaced_driver_restarts_only_on_reconnect_or_resume();
    account_switch_clears_the_replaced_gate();
}

/// Polls `state` from a plain thread until it reads `want`.
fn wait_for_state(engine: &EngineRuntime, want: &SyncState) {
    let state = engine.chat_state();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while *state.borrow() != *want {
        assert!(
            std::time::Instant::now() < deadline,
            "state {:?} never became {want:?}",
            *state.borrow()
        );
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}

/// ADR-040: after close `4012` the engine keeps the session, cursor and pending
/// sends. Ordinary chat reads and sends never restart the driver; the explicit
/// reconnect and a real lifecycle resume do (`PRO-030`). Runs inside the one
/// serial test because the engine is a process-wide singleton.
fn replaced_driver_restarts_only_on_reconnect_or_resume() {
    use ws_support::{ServerAction, WsMsg, start_server};
    let upgrades = Arc::new(AtomicUsize::new(0));
    let seen = upgrades.clone();
    let (server_url, server) = start_server(4, move |idx, info| {
        if idx == 0 {
            assert_eq!(info.path_and_query, "/v1/auth/refresh");
            return ServerAction::Http {
                status: 200,
                body: r#"{"access_token":"access-1","refresh_token":"refresh-2","access_expires_at":"2099-01-01T00:00:00Z"}"#.into(),
            };
        }
        assert!(
            info.is_ws_upgrade,
            "unexpected HTTP {}",
            info.path_and_query
        );
        assert_eq!(info.authorization.as_deref(), Some("Bearer access-1"));
        seen.fetch_add(1, Ordering::SeqCst);
        ServerAction::Ws(Box::new(move |mut conn| {
            assert!(
                matches!(conn.recv(), Some(WsMsg::Text(_))),
                "expected sync.hello"
            );
            if idx < 3 {
                conn.send_close(4012);
                let _ = conn.recv();
            } else {
                while let Some(WsMsg::Text(_)) = conn.recv() {}
            }
        }))
    });
    let dir = tempfile::tempdir().unwrap();
    let engine = EngineRuntime::start(EngineConfig {
        server_url,
        platform: "android".into(),
        device_name: None,
    })
    .unwrap();
    let runner = engine.clone();
    let data_dir = dir.path().to_path_buf();
    let counted = upgrades.clone();
    let (done, completion) = std::sync::mpsc::channel();
    engine.spawn(async move {
        runner.chat_configure(data_dir, vec![1; 32]).await.unwrap();
        let stored = StoredSession {
            user_id: "00000000-0000-0000-0000-000000000001".parse().unwrap(),
            device_id: "00000000-0000-0000-0000-000000000002".parse().unwrap(),
            session_id: "00000000-0000-0000-0000-000000000003".parse().unwrap(),
            refresh_token: "refresh-1".into(),
        };
        let identity = runner.account().unwrap().restore(stored).await.unwrap();
        let mut state = runner.chat_state();
        let chat = runner.chat().await.unwrap();
        tokio::time::timeout(std::time::Duration::from_secs(5), async {
            while *state.borrow_and_update() != SyncState::Replaced {
                state.changed().await.unwrap();
            }
        })
        .await
        .unwrap();
        // Ordinary reads and sends only touch local state.
        let conversation = "00000000-0000-0000-0000-000000000010".parse().unwrap();
        chat.send(conversation, "queued".into()).await.unwrap();
        runner.chat().await.unwrap();
        runner.account_me_cached().await.unwrap();
        tokio::time::sleep(std::time::Duration::from_millis(300)).await;
        assert_eq!(*state.borrow(), SyncState::Replaced);
        assert_eq!(counted.load(Ordering::SeqCst), 1);
        assert_eq!(chat.pending().await.unwrap().len(), 1);
        let account = runner.account().unwrap();
        assert_eq!(
            account.whoami().await.unwrap(),
            relay_core::SessionIdentity {
                user_id: identity.user_id,
                device_id: identity.device_id,
                session_id: identity.session_id,
            }
        );
        // The explicit reconnect starts the next driver at once.
        runner.chat_reconnect().await.unwrap();
        assert_ne!(*state.borrow_and_update(), SyncState::Replaced);
        tokio::time::timeout(std::time::Duration::from_secs(5), async {
            while *state.borrow_and_update() != SyncState::Replaced {
                state.changed().await.unwrap();
            }
        })
        .await
        .unwrap();
        assert_eq!(counted.load(Ordering::SeqCst), 2);
        assert_eq!(chat.pending().await.unwrap().len(), 1);
        done.send(()).unwrap();
    });
    completion
        .recv_timeout(std::time::Duration::from_secs(10))
        .unwrap();
    // A real lifecycle resume may reconnect as well; pause keeps the stopped state.
    engine.pause().unwrap();
    assert_eq!(*engine.chat_state().borrow(), SyncState::Replaced);
    engine.resume().unwrap();
    wait_for_state(&engine, &SyncState::CatchingUp);
    assert_eq!(upgrades.load(Ordering::SeqCst), 3);
    engine.shutdown().unwrap();
    server.join().unwrap();
}

/// ADR-040: the `4012` gate belongs to the replaced session identity. A token
/// rotation of that identity keeps it; restoring another account with no sign-out
/// in between lets that account's ordinary chat calls start sync.
fn account_switch_clears_the_replaced_gate() {
    use ws_support::{ServerAction, WsMsg, start_server};
    const REFRESH: &str = r#"{"access_token":"access-1","refresh_token":"refresh-2","access_expires_at":"2099-01-01T00:00:00Z"}"#;
    let upgrades = Arc::new(AtomicUsize::new(0));
    let seen = upgrades.clone();
    // 0: restore A, 1: A's socket (4012), 2: A rotates again, 3: restore B, 4: B's socket.
    let (server_url, server) = start_server(5, move |idx, info| {
        if matches!(idx, 0 | 2 | 3) {
            assert_eq!(info.path_and_query, "/v1/auth/refresh");
            return ServerAction::Http {
                status: 200,
                body: REFRESH.into(),
            };
        }
        assert!(
            info.is_ws_upgrade,
            "unexpected HTTP {}",
            info.path_and_query
        );
        seen.fetch_add(1, Ordering::SeqCst);
        ServerAction::Ws(Box::new(move |mut conn| {
            assert!(
                matches!(conn.recv(), Some(WsMsg::Text(_))),
                "expected sync.hello"
            );
            if idx == 1 {
                conn.send_close(4012);
                let _ = conn.recv();
            } else {
                while let Some(WsMsg::Text(_)) = conn.recv() {}
            }
        }))
    });
    let dir = tempfile::tempdir().unwrap();
    let engine = EngineRuntime::start(EngineConfig {
        server_url,
        platform: "android".into(),
        device_name: None,
    })
    .unwrap();
    let runner = engine.clone();
    let data_dir = dir.path().to_path_buf();
    let counted = upgrades.clone();
    let (done, completion) = std::sync::mpsc::channel();
    engine.spawn(async move {
        runner.chat_configure(data_dir, vec![1; 32]).await.unwrap();
        let first = StoredSession {
            user_id: "00000000-0000-0000-0000-000000000001".parse().unwrap(),
            device_id: "00000000-0000-0000-0000-000000000002".parse().unwrap(),
            session_id: "00000000-0000-0000-0000-000000000003".parse().unwrap(),
            refresh_token: "refresh-1".into(),
        };
        let account = runner.account().unwrap();
        account.restore(first.clone()).await.unwrap();
        let mut state = runner.chat_state();
        runner.chat().await.unwrap();
        tokio::time::timeout(std::time::Duration::from_secs(5), async {
            while *state.borrow_and_update() != SyncState::Replaced {
                state.changed().await.unwrap();
            }
        })
        .await
        .unwrap();
        // Same identity, new tokens: the gate stays.
        account.restore(first).await.unwrap();
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        runner.chat().await.unwrap();
        tokio::time::sleep(std::time::Duration::from_millis(300)).await;
        assert_eq!(*state.borrow(), SyncState::Replaced);
        assert_eq!(counted.load(Ordering::SeqCst), 1);
        // Another account, with no sign-out observed in between, syncs normally.
        let second = StoredSession {
            user_id: "00000000-0000-0000-0000-000000000011".parse().unwrap(),
            device_id: "00000000-0000-0000-0000-000000000012".parse().unwrap(),
            session_id: "00000000-0000-0000-0000-000000000013".parse().unwrap(),
            refresh_token: "refresh-b".into(),
        };
        account.restore(second).await.unwrap();
        runner.chat().await.unwrap();
        tokio::time::timeout(std::time::Duration::from_secs(5), async {
            while *state.borrow_and_update() != SyncState::CatchingUp {
                state.changed().await.unwrap();
            }
        })
        .await
        .unwrap();
        assert_eq!(counted.load(Ordering::SeqCst), 2);
        done.send(()).unwrap();
    });
    completion
        .recv_timeout(std::time::Duration::from_secs(10))
        .unwrap();
    engine.shutdown().unwrap();
    server.join().unwrap();
}
