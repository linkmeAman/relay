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
    snapshot_limit_requires_explicit_retry();
    account_switch_clears_the_replaced_gate();
    watcher_lifts_the_replaced_gate_on_identity_change_and_login();
    cold_offline_restore_opens_cached_chat_and_recovers_to_live();
    same_identity_offline_restore_keeps_waits_for_explicit_start();
    same_process_switch_to_offline_restored_account_stops_previous_driver_and_isolates_tokens();
    coalesced_a_b_a_stops_old_driver_and_runs_one_new_driver();
    token_rotation_keeps_driver_running_without_restart();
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
    let upgrades = Arc::new(AtomicUsize::new(0));
    let seen = upgrades.clone();
    // 0: restore A, 1: A's socket (4012), 2: A rotates again, 3: restore B, 4: B's socket.
    let (server_url, server) = start_server(5, move |idx, info| {
        if matches!(idx, 0 | 2 | 3) {
            assert_eq!(info.path_and_query, "/v1/auth/refresh");
            return refresh_reply(idx);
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
        // Same identity, new tokens: the gate stays. chat() decides under the chat
        // lock and an ordinary start would publish Connecting at once, so no wait
        // is needed; the watcher's own decision is unit-tested in chat_runtime.rs.
        account.restore(first.clone()).await.unwrap();
        assert!(matches!(
            &*account.session_stream().borrow(),
            relay_core::SessionEvent::Rotated(rotated)
                if rotated.refresh_token == "refresh-3"
                    && rotated.user_id == first.user_id
                    && rotated.device_id == first.device_id
                    && rotated.session_id == first.session_id
        ));
        runner.chat().await.unwrap();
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

/// A refresh answer with tokens unique to step `idx`, so every rotation really
/// changes the credentials.
fn refresh_reply(idx: usize) -> ws_support::ServerAction {
    ws_support::ServerAction::Http {
        status: 200,
        body: format!(
            r#"{{"access_token":"access-{idx}","refresh_token":"refresh-{}","access_expires_at":"2099-01-01T00:00:00Z"}}"#,
            idx + 1
        ),
    }
}

/// Waits on the engine's state stream, with no sleeps, until it reads `want`.
async fn next_state(state: &mut tokio::sync::watch::Receiver<SyncState>, want: SyncState) {
    let reached = tokio::time::timeout(std::time::Duration::from_secs(5), async {
        while *state.borrow_and_update() != want {
            state.changed().await.unwrap();
        }
    })
    .await;
    assert!(reached.is_ok(), "state never became {want:?}");
}

/// ADR-040: the session watcher alone lifts the `4012` gate on a new identity,
/// with no chat() call: a changed device id, then a changed session id. After a
/// logout and a login of the same identity, ordinary chat calls sync again. Each
/// step waits on the state stream or a socket signal, never on a sleep.
fn watcher_lifts_the_replaced_gate_on_identity_change_and_login() {
    use ws_support::{ServerAction, WsMsg, start_server};
    let (opened, sockets) = std::sync::mpsc::channel::<usize>();
    let opened = std::sync::Mutex::new(opened);
    // Refresh: 0 restore A, 2 restore A on another device, 4 restore with another
    // session, 7 login again. Sockets: 1, 3, 5 close with 4012; 8 stays open.
    // 6 is the logout's device revoke.
    let (server_url, server) = start_server(9, move |idx, info| match idx {
        0 | 2 | 4 | 7 => {
            assert_eq!(info.path_and_query, "/v1/auth/refresh");
            refresh_reply(idx)
        }
        6 => {
            assert!(!info.is_ws_upgrade);
            ServerAction::Http {
                status: 204,
                body: String::new(),
            }
        }
        _ => {
            assert!(
                info.is_ws_upgrade,
                "unexpected HTTP {}",
                info.path_and_query
            );
            opened.lock().unwrap().send(idx).unwrap();
            ServerAction::Ws(Box::new(move |mut conn| {
                assert!(
                    matches!(conn.recv(), Some(WsMsg::Text(_))),
                    "expected sync.hello"
                );
                if idx == 8 {
                    while let Some(WsMsg::Text(_)) = conn.recv() {}
                } else {
                    conn.send_close(4012);
                    let _ = conn.recv();
                }
            }))
        }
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
    let (done, completion) = std::sync::mpsc::channel();
    engine.spawn(async move {
        runner.chat_configure(data_dir, vec![1; 32]).await.unwrap();
        let account = runner.account().unwrap();
        let mut state = runner.chat_state();
        let first = StoredSession {
            user_id: "00000000-0000-0000-0000-000000000001".parse().unwrap(),
            device_id: "00000000-0000-0000-0000-000000000002".parse().unwrap(),
            session_id: "00000000-0000-0000-0000-000000000003".parse().unwrap(),
            refresh_token: "refresh-1".into(),
        };
        let other_device = StoredSession {
            device_id: "00000000-0000-0000-0000-000000000022".parse().unwrap(),
            ..first.clone()
        };
        let other_session = StoredSession {
            session_id: "00000000-0000-0000-0000-000000000033".parse().unwrap(),
            ..other_device.clone()
        };
        account.restore(first).await.unwrap();
        runner.chat().await.unwrap();
        next_state(&mut state, SyncState::Replaced).await;
        // Only the device id changes; the watcher lifts the gate on its own.
        account.restore(other_device).await.unwrap();
        next_state(&mut state, SyncState::Offline { retry_in_ms: 0 }).await;
        runner.chat().await.unwrap();
        next_state(&mut state, SyncState::Replaced).await;
        // Only the session id changes; again the watcher alone lifts it.
        account.restore(other_session.clone()).await.unwrap();
        next_state(&mut state, SyncState::Offline { retry_in_ms: 0 }).await;
        runner.chat().await.unwrap();
        next_state(&mut state, SyncState::Replaced).await;
        // Logout, then login of the same identity: sync starts normally.
        let _ = account.logout().await;
        next_state(&mut state, SyncState::SignedOut).await;
        account.restore(other_session).await.unwrap();
        runner.chat().await.unwrap();
        next_state(&mut state, SyncState::CatchingUp).await;
        done.send(()).unwrap();
    });
    completion
        .recv_timeout(std::time::Duration::from_secs(15))
        .unwrap();
    let opened: Vec<_> = sockets.try_iter().collect();
    assert_eq!(opened, [1, 3, 5, 8], "one socket per allowed start");
    engine.shutdown().unwrap();
    server.join().unwrap();
}

/// P5: cold-offline `restore` returns `Ok(stored)` with no `SessionEvent`,
/// opens cached `/me` and local chat/pending sends via `chat()`, backs off
/// without ever sending an empty Bearer WS upgrade, and recovers on reconnect.
fn cold_offline_restore_opens_cached_chat_and_recovers_to_live() {
    use ws_support::{ServerAction, WsMsg, start_server};

    let dir = tempfile::tempdir().unwrap();
    let stored = StoredSession {
        user_id: "00000000-0000-0000-0000-000000000001".parse().unwrap(),
        device_id: "00000000-0000-0000-0000-000000000002".parse().unwrap(),
        session_id: "00000000-0000-0000-0000-000000000003".parse().unwrap(),
        refresh_token: "refresh-1".into(),
    };
    let conversation: relay_domain::ConversationId =
        "00000000-0000-0000-0000-000000000010".parse().unwrap();

    // Seed encrypted local store with cached conversation and /me.
    {
        let db_path = dir.path().join(format!("relay-{}.db", stored.user_id));
        let store = relay_storage::Store::open(&db_path, &[1; 32]).unwrap();
        store
            .upsert_conversation(&relay_storage::ConversationRow {
                peer_deleted: false,
                id: conversation,
                peer_user_id: "00000000-0000-0000-0000-000000000011".parse().unwrap(),
                peer_handle: "peer".into(),
                last_sequence: relay_domain::SequenceNumber(0),
                last_activity: "2026-12-09T00:00:00Z".into(),
                created_at: None,
                reported: relay_storage::ReportedCursors::default(),
                contact_state: None,
            })
            .unwrap();
        let me_json = serde_json::json!({
            "user_id": stored.user_id.to_string(),
            "handle": "alice",
            "email": "alice@example.test",
        })
        .to_string();
        store.put_setting("me", &me_json).unwrap();
    }

    // 0: cold restore refresh fails (503 internal), 1: SyncDriver pre-connect fails (503),
    // 2: SyncDriver retry refresh succeeds -> access-2, 3: WS upgrade with Bearer access-2.
    let (sent_msg, sent_msg_rx) = std::sync::mpsc::channel::<String>();
    let sent_msg = std::sync::Mutex::new(sent_msg);
    let empty_bearer_seen = Arc::new(AtomicBool::new(false));
    let empty_flag = empty_bearer_seen.clone();
    let (server_url, server) = start_server(4, move |idx, info| {
        if info.is_ws_upgrade
            && info
                .authorization
                .as_deref()
                .is_some_and(|a| a.trim() == "Bearer")
        {
            empty_flag.store(true, Ordering::SeqCst);
        }
        match idx {
            0 | 1 => {
                assert_eq!(info.path_and_query, "/v1/auth/refresh");
                ServerAction::Http {
                    status: 503,
                    body: r#"{"code":"internal","message":"unavailable"}"#.into(),
                }
            }
            2 => {
                assert_eq!(info.path_and_query, "/v1/auth/refresh");
                ServerAction::Http {
                    status: 200,
                    body: r#"{"access_token":"access-2","refresh_token":"refresh-2","access_expires_at":"2099-01-01T00:00:00Z"}"#.into(),
                }
            }
            _ => {
                assert!(info.is_ws_upgrade);
                assert_eq!(info.authorization.as_deref(), Some("Bearer access-2"));
                let sent_msg = sent_msg.lock().unwrap().clone();
                ServerAction::Ws(Box::new(move |mut conn| {
                    assert!(
                        matches!(conn.recv(), Some(WsMsg::Text(_))),
                        "expected sync.hello"
                    );
                    conn.send_json(&serde_json::json!({
                        "version": 1,
                        "type": "sync.caught_up",
                        "payload": { "head": 0 }
                    }));
                    while let Some(WsMsg::Text(text)) = conn.recv() {
                        if text.contains("message.send") {
                            let _ = sent_msg.send(text);
                            break;
                        }
                    }
                }))
            }
        }
    });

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
        let account = runner.account().unwrap();
        let mut events = account.session_stream();
        events.borrow_and_update();

        assert_eq!(account.restore(stored.clone()).await, Ok(stored));
        assert!(!events.has_changed().unwrap());

        let cached_me = runner.account_me_cached().await.unwrap().unwrap();
        assert_eq!(cached_me.handle, "alice");

        let chat = runner.chat().await.unwrap();
        assert_eq!(chat.conversations().await.unwrap().len(), 1);
        chat.send(conversation, "queued offline".into())
            .await
            .unwrap();

        let mut state = runner.chat_state();
        tokio::time::timeout(std::time::Duration::from_secs(10), async {
            while *state.borrow_and_update() != SyncState::Live {
                state.changed().await.unwrap();
            }
        })
        .await
        .unwrap();
        assert!(matches!(
            &*events.borrow_and_update(),
            relay_core::SessionEvent::Rotated(s) if s.refresh_token == "refresh-2"
        ));
        done.send(()).unwrap();
    });
    completion
        .recv_timeout(std::time::Duration::from_secs(15))
        .unwrap();
    let msg = sent_msg_rx
        .recv_timeout(std::time::Duration::from_secs(5))
        .unwrap();
    assert!(msg.contains("queued offline"));
    assert!(!empty_bearer_seen.load(Ordering::SeqCst));
    engine.shutdown().unwrap();
    server.join().unwrap();
}

/// P5 + ADR-040/ADR-042: a same-identity offline `restore` keeps the
/// `waits_for_explicit_start` gate (`Replaced` / `ConnectionFailed`); only
/// `chat_reconnect()` or `resume()` restarts the driver.
fn same_identity_offline_restore_keeps_waits_for_explicit_start() {
    use ws_support::{ServerAction, WsMsg, start_server};

    let upgrades = Arc::new(AtomicUsize::new(0));
    let seen = upgrades.clone();
    // 0: online restore, 1: WS closes 4012, 2: same-identity offline restore (503),
    // 3: explicit reconnect refresh, 4: WS stays open. The offline restore supplies the
    // token request 0 used up, so from then on its replacement is presented.
    let (server_url, server) = start_server(5, move |idx, info| match idx {
        0 | 3 => {
            assert_eq!(info.path_and_query, "/v1/auth/refresh");
            let supplied = if idx == 0 { "refresh-1" } else { "refresh-2" };
            assert_eq!(info.body["refresh_token"], supplied);
            refresh_reply(idx + 1)
        }
        2 => {
            assert_eq!(info.path_and_query, "/v1/auth/refresh");
            assert_eq!(info.body["refresh_token"], "refresh-2");
            ServerAction::Http {
                status: 503,
                body: r#"{"code":"internal","message":"offline"}"#.into(),
            }
        }
        _ => {
            assert!(info.is_ws_upgrade);
            seen.fetch_add(1, Ordering::SeqCst);
            ServerAction::Ws(Box::new(move |mut conn| {
                assert!(matches!(conn.recv(), Some(WsMsg::Text(_))));
                if idx == 1 {
                    conn.send_close(4012);
                    let _ = conn.recv();
                } else {
                    while let Some(WsMsg::Text(_)) = conn.recv() {}
                }
            }))
        }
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
        let account = runner.account().unwrap();
        account.restore(stored.clone()).await.unwrap();
        let mut state = runner.chat_state();
        runner.chat().await.unwrap();
        next_state(&mut state, SyncState::Replaced).await;

        let held = StoredSession {
            refresh_token: "refresh-2".into(),
            ..stored.clone()
        };
        assert_eq!(account.restore(stored).await, Ok(held));
        runner.chat().await.unwrap();
        // A start publishes `Connecting` before `chat` returns, and a driver it started
        // would take the server's refresh slot: either shows without waiting.
        assert_eq!(*state.borrow(), SyncState::Replaced);
        assert_eq!(counted.load(Ordering::SeqCst), 1);

        runner.chat_reconnect().await.unwrap();
        next_state(&mut state, SyncState::CatchingUp).await;
        assert_eq!(counted.load(Ordering::SeqCst), 2);
        done.send(()).unwrap();
    });
    completion
        .recv_timeout(std::time::Duration::from_secs(10))
        .unwrap();
    engine.shutdown().unwrap();
    server.join().unwrap();
}

/// P5: switching in the same process from active account A to an offline-restored
/// account B stops A's driver immediately and never mixes A's and B's tokens.
fn same_process_switch_to_offline_restored_account_stops_previous_driver_and_isolates_tokens() {
    use ws_support::{ServerAction, WsMsg, start_server};

    let (a_closed_tx, a_closed_rx) = std::sync::mpsc::channel::<()>();
    let a_closed_tx = std::sync::Mutex::new(a_closed_tx);
    let log = Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
    let log_srv = log.clone();
    // 0: restore A (refresh-A -> access-A)
    // 1: WS A (Bearer access-A -> caught_up, stays open until client closes)
    // 2: restore B fails transiently (503 on refresh-B)
    // 3: B driver pre-connect refresh fails transiently once (503 on refresh-B)
    // 4: B driver pre-connect refresh succeeds (refresh-B -> access-B)
    // 5: WS B (Bearer access-B -> caught_up)
    let (server_url, server) = start_server(6, move |idx, info| {
        let auth = info.authorization.clone().unwrap_or_default();
        let body_tok = info
            .body
            .get("refresh_token")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_owned();
        log_srv.lock().unwrap().push(format!(
            "idx={idx}:ws={}:path={}:auth={auth}:rt={body_tok}",
            info.is_ws_upgrade, info.path_and_query
        ));
        match idx {
            0 => {
                assert_eq!(info.path_and_query, "/v1/auth/refresh");
                assert_eq!(body_tok, "refresh-A");
                ServerAction::Http {
                    status: 200,
                    body: r#"{"access_token":"access-A","refresh_token":"refresh-A2","access_expires_at":"2099-01-01T00:00:00Z"}"#.into(),
                }
            }
            1 => {
                assert!(info.is_ws_upgrade);
                assert_eq!(auth, "Bearer access-A");
                let closed = a_closed_tx.lock().unwrap().clone();
                ServerAction::Ws(Box::new(move |mut conn| {
                    assert!(matches!(conn.recv(), Some(WsMsg::Text(_))));
                    conn.send_json(&serde_json::json!({
                        "version": 1,
                        "type": "sync.caught_up",
                        "payload": { "head": 0 }
                    }));
                    while let Some(WsMsg::Text(_)) = conn.recv() {}
                    let _ = closed.send(());
                }))
            }
            2 | 3 => {
                assert_eq!(info.path_and_query, "/v1/auth/refresh");
                assert_eq!(body_tok, "refresh-B");
                ServerAction::Http {
                    status: 503,
                    body: r#"{"code":"internal","message":"offline"}"#.into(),
                }
            }
            4 => {
                assert_eq!(info.path_and_query, "/v1/auth/refresh");
                assert_eq!(body_tok, "refresh-B");
                ServerAction::Http {
                    status: 200,
                    body: r#"{"access_token":"access-B","refresh_token":"refresh-B2","access_expires_at":"2099-01-01T00:00:00Z"}"#.into(),
                }
            }
            _ => {
                assert!(info.is_ws_upgrade);
                assert_eq!(auth, "Bearer access-B");
                ServerAction::Ws(Box::new(move |mut conn| {
                    assert!(matches!(conn.recv(), Some(WsMsg::Text(_))));
                    conn.send_json(&serde_json::json!({
                        "version": 1,
                        "type": "sync.caught_up",
                        "payload": { "head": 0 }
                    }));
                    while let Some(WsMsg::Text(_)) = conn.recv() {}
                }))
            }
        }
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
    let (done, completion) = std::sync::mpsc::channel();
    engine.spawn(async move {
        runner.chat_configure(data_dir, vec![1; 32]).await.unwrap();
        let account = runner.account().unwrap();
        let mut events = account.session_stream();
        events.borrow_and_update();
        let mut state = runner.chat_state();

        let session_a = StoredSession {
            user_id: "00000000-0000-0000-0000-000000000001".parse().unwrap(),
            device_id: "00000000-0000-0000-0000-000000000002".parse().unwrap(),
            session_id: "00000000-0000-0000-0000-000000000003".parse().unwrap(),
            refresh_token: "refresh-A".into(),
        };
        let session_b = StoredSession {
            user_id: "00000000-0000-0000-0000-000000000011".parse().unwrap(),
            device_id: "00000000-0000-0000-0000-000000000012".parse().unwrap(),
            session_id: "00000000-0000-0000-0000-000000000013".parse().unwrap(),
            refresh_token: "refresh-B".into(),
        };

        account.restore(session_a).await.unwrap();
        runner.chat().await.unwrap();
        next_state(&mut state, SyncState::Live).await;
        events.borrow_and_update();

        // Switch directly to offline-restored B without logout().
        assert_eq!(
            account.restore(session_b.clone()).await,
            Ok(session_b.clone())
        );
        assert!(!events.has_changed().unwrap());

        // A's driver and WebSocket must stop right away, before B opens chat().
        tokio::task::spawn_blocking(move || {
            let closed = a_closed_rx.recv_timeout(std::time::Duration::from_secs(5));
            assert!(
                closed.is_ok(),
                "switching to offline-restored B must stop A's driver"
            );
        })
        .await
        .unwrap();

        runner.chat().await.unwrap();
        next_state(&mut state, SyncState::Live).await;
        assert!(matches!(
            &*events.borrow_and_update(),
            relay_core::SessionEvent::Rotated(s)
                if s.user_id == session_b.user_id && s.refresh_token == "refresh-B2"
        ));
        done.send(()).unwrap();
    });
    completion
        .recv_timeout(std::time::Duration::from_secs(15))
        .unwrap();
    engine.shutdown().unwrap();
    server.join().unwrap();
    let entries = log.lock().unwrap();
    assert_eq!(entries.len(), 6);
    assert!(entries.iter().all(|e| !e.ends_with("auth=Bearer :rt=")));
}

/// Coalesced `A -> B -> A` via `EngineRuntime`: stops A's old driver and runs
/// exactly one new driver for the new A generation.
fn coalesced_a_b_a_stops_old_driver_and_runs_one_new_driver() {
    use ws_support::{ServerAction, WsMsg, start_server};

    let upgrades = Arc::new(AtomicUsize::new(0));
    let seen = upgrades.clone();
    let (a1_closed_tx, a1_closed_rx) = std::sync::mpsc::channel::<()>();
    let a1_closed_tx = std::sync::Mutex::new(a1_closed_tx);

    // 0: restore A (access-a1)
    // 1: WS A1 (closes when client stops)
    // 2: restore B (access-b)
    // 3: restore A again (access-a2)
    // 4: WS A2 (stays open)
    let (server_url, server) = start_server(5, move |idx, info| match idx {
        0 => {
            assert_eq!(info.path_and_query, "/v1/auth/refresh");
            ServerAction::Http {
                status: 200,
                body: r#"{"access_token":"access-a1","refresh_token":"refresh-a1-next","access_expires_at":"2099-01-01T00:00:00Z"}"#.into(),
            }
        }
        1 => {
            assert!(info.is_ws_upgrade);
            assert_eq!(info.authorization.as_deref(), Some("Bearer access-a1"));
            seen.fetch_add(1, Ordering::SeqCst);
            let closed = a1_closed_tx.lock().unwrap().clone();
            ServerAction::Ws(Box::new(move |mut conn| {
                assert!(matches!(conn.recv(), Some(WsMsg::Text(_))));
                conn.send_json(&serde_json::json!({
                    "version": 1,
                    "type": "sync.caught_up",
                    "payload": { "head": 0 }
                }));
                while let Some(WsMsg::Text(_)) = conn.recv() {}
                let _ = closed.send(());
            }))
        }
        2 => {
            assert_eq!(info.path_and_query, "/v1/auth/refresh");
            ServerAction::Http {
                status: 200,
                body: r#"{"access_token":"access-b","refresh_token":"refresh-b-next","access_expires_at":"2099-01-01T00:00:00Z"}"#.into(),
            }
        }
        3 => {
            assert_eq!(info.path_and_query, "/v1/auth/refresh");
            ServerAction::Http {
                status: 200,
                body: r#"{"access_token":"access-a2","refresh_token":"refresh-a2-next","access_expires_at":"2099-01-01T00:00:00Z"}"#.into(),
            }
        }
        _ => {
            assert!(info.is_ws_upgrade);
            assert_eq!(info.authorization.as_deref(), Some("Bearer access-a2"));
            seen.fetch_add(1, Ordering::SeqCst);
            ServerAction::Ws(Box::new(move |mut conn| {
                assert!(matches!(conn.recv(), Some(WsMsg::Text(_))));
                conn.send_json(&serde_json::json!({
                    "version": 1,
                    "type": "sync.caught_up",
                    "payload": { "head": 0 }
                }));
                while let Some(WsMsg::Text(_)) = conn.recv() {}
            }))
        }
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
    let (done, completion) = std::sync::mpsc::channel();
    engine.spawn(async move {
        runner.chat_configure(data_dir, vec![1; 32]).await.unwrap();
        let account = runner.account().unwrap();
        let mut state = runner.chat_state();

        let session_a = StoredSession {
            user_id: "00000000-0000-0000-0000-000000000001".parse().unwrap(),
            device_id: "00000000-0000-0000-0000-000000000002".parse().unwrap(),
            session_id: "00000000-0000-0000-0000-000000000003".parse().unwrap(),
            refresh_token: "refresh-a1".into(),
        };
        let session_b = StoredSession {
            user_id: "00000000-0000-0000-0000-000000000011".parse().unwrap(),
            device_id: "00000000-0000-0000-0000-000000000012".parse().unwrap(),
            session_id: "00000000-0000-0000-0000-000000000013".parse().unwrap(),
            refresh_token: "refresh-b".into(),
        };

        account.restore(session_a.clone()).await.unwrap();
        runner.chat().await.unwrap();
        next_state(&mut state, SyncState::Live).await;

        account.restore(session_b).await.unwrap();
        account
            .restore(StoredSession {
                refresh_token: "refresh-a2".into(),
                ..session_a
            })
            .await
            .unwrap();

        tokio::task::spawn_blocking(move || {
            let closed = a1_closed_rx.recv_timeout(std::time::Duration::from_secs(5));
            assert!(closed.is_ok(), "A's old driver must stop on A -> B -> A");
        })
        .await
        .unwrap();

        runner.chat().await.unwrap();
        next_state(&mut state, SyncState::Live).await;
        // Repeated chat() must not start another driver.
        runner.chat().await.unwrap();
        assert_eq!(*state.borrow(), SyncState::Live);
        done.send(()).unwrap();
    });
    completion
        .recv_timeout(std::time::Duration::from_secs(15))
        .unwrap();
    assert_eq!(upgrades.load(Ordering::SeqCst), 2);
    engine.shutdown().unwrap();
    server.join().unwrap();
}

/// A token rotation on the active session forwards `auth.refresh` in-band and
/// never restarts the running driver.
fn token_rotation_keeps_driver_running_without_restart() {
    use ws_support::{ServerAction, WsMsg, start_server};

    let upgrades = Arc::new(AtomicUsize::new(0));
    let seen = upgrades.clone();
    let (auth_tx, auth_rx) = std::sync::mpsc::channel::<String>();
    let auth_tx = std::sync::Mutex::new(auth_tx);

    // 0: restore A -> access-1
    // 1: WS upgrade (receives auth.refresh with access-2)
    // 2: GET /v1/me -> 401
    // 3: POST /v1/auth/refresh -> access-2
    // 4: GET /v1/me -> 200
    let (server_url, server) = start_server(5, move |idx, info| match idx {
        0 => {
            assert_eq!(info.path_and_query, "/v1/auth/refresh");
            ServerAction::Http {
                status: 200,
                body: r#"{"access_token":"access-1","refresh_token":"refresh-2","access_expires_at":"2099-01-01T00:00:00Z"}"#.into(),
            }
        }
        1 => {
            assert!(info.is_ws_upgrade);
            assert_eq!(info.authorization.as_deref(), Some("Bearer access-1"));
            seen.fetch_add(1, Ordering::SeqCst);
            let auth_tx = auth_tx.lock().unwrap().clone();
            ServerAction::Ws(Box::new(move |mut conn| {
                assert!(matches!(conn.recv(), Some(WsMsg::Text(_))));
                conn.send_json(&serde_json::json!({
                    "version": 1,
                    "type": "sync.caught_up",
                    "payload": { "head": 0 }
                }));
                while let Some(WsMsg::Text(text)) = conn.recv() {
                    if text.contains("auth.refresh") {
                        let _ = auth_tx.send(text);
                    }
                }
            }))
        }
        2 => {
            assert_eq!(info.path_and_query, "/v1/me");
            ServerAction::Http {
                status: 401,
                body: r#"{"code":"unauthorized","message":"expired"}"#.into(),
            }
        }
        3 => {
            assert_eq!(info.path_and_query, "/v1/auth/refresh");
            ServerAction::Http {
                status: 200,
                body: r#"{"access_token":"access-2","refresh_token":"refresh-3","access_expires_at":"2099-01-01T00:00:00Z"}"#.into(),
            }
        }
        _ => {
            assert_eq!(info.path_and_query, "/v1/me");
            assert_eq!(info.authorization.as_deref(), Some("Bearer access-2"));
            ServerAction::Http {
                status: 200,
                body: r#"{"user_id":"00000000-0000-0000-0000-000000000001","handle":"alice","email":"alice@example.test","email_verified_at":"2026-12-08T00:00:00Z","created_at":"2026-12-08T00:00:00Z"}"#.into(),
            }
        }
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
    let (done, completion) = std::sync::mpsc::channel();
    engine.spawn(async move {
        runner.chat_configure(data_dir, vec![1; 32]).await.unwrap();
        let account = runner.account().unwrap();
        let mut state = runner.chat_state();
        let stored = StoredSession {
            user_id: "00000000-0000-0000-0000-000000000001".parse().unwrap(),
            device_id: "00000000-0000-0000-0000-000000000002".parse().unwrap(),
            session_id: "00000000-0000-0000-0000-000000000003".parse().unwrap(),
            refresh_token: "refresh-1".into(),
        };
        account.restore(stored).await.unwrap();
        runner.chat().await.unwrap();
        next_state(&mut state, SyncState::Live).await;

        let me = runner.account_me().await.unwrap();
        assert_eq!(me.handle, "alice");
        runner.chat().await.unwrap();
        assert_eq!(*state.borrow(), SyncState::Live);
        done.send(()).unwrap();
    });
    completion
        .recv_timeout(std::time::Duration::from_secs(15))
        .unwrap();
    let frame = auth_rx
        .recv_timeout(std::time::Duration::from_secs(5))
        .unwrap();
    assert!(frame.contains("access-2"));
    assert_eq!(upgrades.load(Ordering::SeqCst), 1);
    engine.shutdown().unwrap();
    server.join().unwrap();
}

fn snapshot_limit_requires_explicit_retry() {
    use ws_support::{ServerAction, WsMsg, start_server};
    let upgrades = Arc::new(AtomicUsize::new(0));
    let seen = upgrades.clone();
    let (server_url, server) = start_server(5, move |idx, info| {
        match idx {
        0 => ServerAction::Http {
            status: 200,
            body: r#"{"access_token":"access-1","refresh_token":"refresh-2","access_expires_at":"2099-01-01T00:00:00Z"}"#.into(),
        },
        1 => {
            assert!(info.is_ws_upgrade);
            seen.fetch_add(1, Ordering::SeqCst);
            ServerAction::Ws(Box::new(move |mut conn| {
                assert!(matches!(conn.recv(), Some(WsMsg::Text(_))));
                for head in [1, 2] {
                    conn.send_json(&serde_json::json!({"version": 1, "type": "sync.reset_required", "payload": {"head": head}}));
                    assert!(matches!(conn.recv(), Some(WsMsg::Text(_))));
                }
                conn.send_json(&serde_json::json!({"version": 1, "type": "sync.reset_required", "payload": {"head": 3}}));
                let _ = conn.recv();
            }))
        }
        2 | 3 => {
            assert!(info.path_and_query.starts_with("/v1/conversations"));
            ServerAction::Http { status: 200, body: r#"{"conversations":[]}"#.into() }
        }
        4 => {
            assert!(info.is_ws_upgrade);
            seen.fetch_add(1, Ordering::SeqCst);
            ServerAction::Ws(Box::new(move |mut conn| {
                assert!(matches!(conn.recv(), Some(WsMsg::Text(_))));
                conn.send_json(&serde_json::json!({"version": 1, "type": "sync.caught_up", "payload": {"head": 2}}));
                while let Some(WsMsg::Text(_)) = conn.recv() {}
            }))
        }
        _ => unreachable!(),
    }
    });
    let dir = tempfile::tempdir().unwrap();
    let engine = EngineRuntime::start(EngineConfig {
        server_url,
        platform: "android".into(),
        device_name: None,
    })
    .unwrap();
    let runner = engine.clone();
    let path = dir.path().to_path_buf();
    let (done, completion) = std::sync::mpsc::channel();
    engine.spawn(async move {
        runner.chat_configure(path, vec![1; 32]).await.unwrap();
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
        let mut state = runner.chat_state();
        runner.chat().await.unwrap();
        tokio::time::timeout(std::time::Duration::from_secs(5), async {
            while *state.borrow_and_update() != SyncState::ConnectionFailed {
                state.changed().await.unwrap();
            }
        })
        .await
        .unwrap();
        runner.chat().await.unwrap();
        assert_eq!(upgrades.load(Ordering::SeqCst), 1);
        runner.chat_reconnect().await.unwrap();
        tokio::time::timeout(std::time::Duration::from_secs(5), async {
            while *state.borrow_and_update() != SyncState::Live {
                state.changed().await.unwrap();
            }
        })
        .await
        .unwrap();
        assert_eq!(upgrades.load(Ordering::SeqCst), 2);
        done.send(()).unwrap();
    });
    completion
        .recv_timeout(std::time::Duration::from_secs(10))
        .unwrap();
    engine.shutdown().unwrap();
    server.join().unwrap();
}
