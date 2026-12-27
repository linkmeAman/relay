#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use crate::{
    commands::renew,
    ws_support::{ServerAction, WsMsg, start_server},
};

use super::*;
use relay_domain::{ClientMessageId, ConversationId, DeviceId, MessageId, SessionId, UserId};
use relay_protocol::http::LoginResponse;
use serde_json::{Value, json};
use std::{
    fs,
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
};

pub(super) fn test_state(server_url: String) -> State {
    State {
        server_url,
        session: Some(LoginResponse {
            access_token: "test-access".into(),
            refresh_token: "test-refresh".into(),
            user_id: "019b0000-0000-7000-8000-000000000010"
                .parse::<UserId>()
                .unwrap(),
            device_id: "019b0000-0000-7000-8000-000000000020"
                .parse::<DeviceId>()
                .unwrap(),
            session_id: "019b0000-0000-7000-8000-000000000030"
                .parse::<SessionId>()
                .unwrap(),
            access_expires_at: "2099-12-08T00:00:00Z".into(),
            push_enabled: false,
        }),
        event_cursor: None,
    }
}

pub(super) fn fast_schedule() -> ReconnectSchedule {
    ReconnectSchedule {
        base: Duration::from_millis(5),
        factor: 2,
        max_delay: Duration::from_millis(20),
        healthy_reset: Duration::from_secs(30),
    }
}

#[test]
fn formats_event_lines_with_some_and_none_sequence() {
    let conv = "019b0000-0000-7000-8000-000000000100"
        .parse::<ConversationId>()
        .unwrap();
    let msg = "019b0000-0000-7000-8000-000000000200"
        .parse::<MessageId>()
        .unwrap();
    let event = Event {
        event_seq: EventSeq(7),
        event_type: EventType::MessageNew,
        conversation_id: conv,
        message_id: Some(msg),
        sequence_number: Some(SequenceNumber(42)),
        actor_id: None,
    };
    assert_eq!(
        format_event_line(&event),
        format!("event\t7\tmessage.new\t{conv}\t#42")
    );
    assert_eq!(OptSequence::into_opt(None::<SequenceNumber>), None);
    assert_eq!(
        OptSequence::into_opt(Some(SequenceNumber(5))),
        Some(SequenceNumber(5))
    );
}

#[test]
fn formats_message_body_lines_for_me_them_and_unavailable() {
    let me = "019b0000-0000-7000-8000-000000000010"
        .parse::<UserId>()
        .unwrap();
    let them = "019b0000-0000-7000-8000-000000000011"
        .parse::<UserId>()
        .unwrap();
    let device = "019b0000-0000-7000-8000-000000000020"
        .parse::<DeviceId>()
        .unwrap();
    let client_msg = "019b0000-0000-7000-8000-000000000030"
        .parse::<ClientMessageId>()
        .unwrap();
    let msg_id = "019b0000-0000-7000-8000-000000000200"
        .parse::<MessageId>()
        .unwrap();

    let make_msg = |sender_id, body: Option<&str>, parked| relay_protocol::http::MessageSummary {
        id: msg_id,
        sequence_number: SequenceNumber(42),
        sender_id,
        sender_device_id: device,
        client_message_id: client_msg,
        content_type: "text/plain".into(),
        body: body.map(str::to_owned),
        created_at: "2026-12-09T00:00:00Z".into(),
        parked,
    };

    let mine = make_msg(me, Some("hello"), false);
    assert_eq!(
        format_message_body_line(Some((&mine, me)), SequenceNumber(42)),
        "  me: hello"
    );

    let theirs = make_msg(them, Some("hi\nthere"), false);
    assert_eq!(
        format_message_body_line(Some((&theirs, me)), SequenceNumber(42)),
        "  them: hi\\nthere"
    );

    let parked = make_msg(them, None, true);
    assert_eq!(
        format_message_body_line(Some((&parked, me)), SequenceNumber(42)),
        "  them: [removed]"
    );

    assert_eq!(
        format_message_body_line(None, SequenceNumber(42)),
        "  (message #42 unavailable)"
    );
}

#[tokio::test]
async fn listen_transient_drops_exhaust_five_reconnect_attempts() {
    let connections = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let connections_srv = Arc::clone(&connections);
    // 1 initial connection + 5 reconnect attempts = 6 total connections.
    let (url, thread) = start_server(6, move |_idx, info| {
        assert!(info.is_ws_upgrade);
        connections_srv.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        ServerAction::Ws(Box::new(|mut conn| {
            let _ = conn.recv();
            // Drop connection immediately (transient close without 4001/4002).
        }))
    });

    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!(
        "../../.scratch/cl3-unit-listen-{}",
        std::process::id()
    ));
    let store = Store { dir: dir.clone() };
    let mut state = test_state(url.clone());
    let api = ApiClient::new(url).unwrap();

    let err = listen_with_schedule(&api, &store, &mut state, None, fast_schedule())
        .await
        .unwrap_err();
    assert!(matches!(err, Error::ReconnectExhausted));
    thread.join().unwrap();
    assert_eq!(connections.load(std::sync::atomic::Ordering::SeqCst), 6);
    let _ = fs::remove_dir_all(dir);
}

/// E3: a history body that keeps failing transiently is retried a bounded number of times;
/// the event is then left unacknowledged and the reconnect resumes from the old cursor.
#[tokio::test]
async fn listen_leaves_event_unacked_after_bounded_history_retries() {
    let frames = Arc::new(Mutex::new(Vec::<String>::new()));
    let history_calls = Arc::new(AtomicUsize::new(0));
    let resumed_cursor = Arc::new(Mutex::new(None::<Value>));
    let (frames_srv, calls_srv, resumed_srv) = (
        Arc::clone(&frames),
        Arc::clone(&history_calls),
        Arc::clone(&resumed_cursor),
    );
    let last = HISTORY_MAX_ATTEMPTS as usize + 1;
    // WS, HISTORY_MAX_ATTEMPTS failing history reads, then the reconnect.
    let (url, thread) = start_server(last + 1, move |idx, info| {
        if idx == 0 {
            let frames_srv = Arc::clone(&frames_srv);
            return ServerAction::Ws(Box::new(move |mut conn| {
                let _ = conn.recv();
                conn.send_json(&json!({"version": 1, "type": "event", "payload": {
                    "event_seq": 1, "event_type": "message.new",
                    "conversation_id": "019b0000-0000-7000-8000-000000000100",
                    "message_id": "019b0000-0000-7000-8000-000000000200",
                    "sequence_number": 10
                }}));
                while let Some(WsMsg::Text(text)) = conn.recv() {
                    frames_srv.lock().unwrap().push(text);
                }
            }));
        }
        if idx == last {
            assert!(info.is_ws_upgrade);
            let resumed_srv = Arc::clone(&resumed_srv);
            return ServerAction::Ws(Box::new(move |mut conn| {
                let Some(WsMsg::Text(raw)) = conn.recv() else {
                    panic!("expected sync.hello");
                };
                let hello: Value = serde_json::from_str(&raw).unwrap();
                *resumed_srv.lock().unwrap() = Some(hello["payload"]["cursor"].clone());
                conn.send_close(4002);
                let _ = conn.recv();
            }));
        }
        assert!(!info.is_ws_upgrade);
        calls_srv.fetch_add(1, Ordering::SeqCst);
        ServerAction::Http {
            status: 503,
            body: json!({"code": "internal", "message": "unavailable"}).to_string(),
        }
    });

    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!(
        "../../.scratch/g2-unit-history-retry-{}",
        std::process::id()
    ));
    let store = Store { dir: dir.clone() };
    let mut state = test_state(url.clone());
    let api = ApiClient::new(url).unwrap();

    let err = tokio::time::timeout(
        Duration::from_secs(10),
        listen_with_schedule(&api, &store, &mut state, None, fast_schedule()),
    )
    .await
    .expect("history retries must be bounded")
    .unwrap_err();
    assert!(matches!(err, Error::Ws(WsError::SessionRevoked)));
    thread.join().unwrap();
    assert_eq!(
        history_calls.load(Ordering::SeqCst),
        HISTORY_MAX_ATTEMPTS as usize
    );
    assert!(
        frames.lock().unwrap().is_empty(),
        "an event whose body was never shown must not be acknowledged"
    );
    assert_eq!(*resumed_cursor.lock().unwrap(), Some(json!(0)));
    let _ = fs::remove_dir_all(dir);
}

pub(super) fn scratch_dir(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join(format!("../../.scratch/{name}-{}", std::process::id()))
}

#[tokio::test]
async fn server_switch_waits_for_session_lock_and_survives_concurrent_cursor_commit() {
    use crate::{args::Command, commands::execute};

    let dir = scratch_dir("server-lock-race");
    let _ = fs::remove_dir_all(&dir);
    let store = Store { dir: dir.clone() };
    let old_url = "http://127.0.0.1:8080".to_owned();
    let new_url = "http://127.0.0.1:9090".to_owned();

    let mut initial = test_state(old_url.clone());
    initial.event_cursor = Some(EventSeq(5));
    let setup_lock = store.lock().await.unwrap();
    store.persist(&setup_lock, &initial).unwrap();
    drop(setup_lock);

    // Hold session.lock as an in-flight cursor commit does while writing.
    let lock = store.lock().await.unwrap();
    let mut listener_state = store.load().unwrap();
    let mut server_state = store.load().unwrap();

    let mut server_fut = Box::pin(execute(
        Command::Server(new_url.clone()),
        None,
        &store,
        &mut server_state,
    ));

    tokio::time::pause();
    let virtual_start = tokio::time::Instant::now();
    let waited = tokio::select! {
        biased;
        res = &mut server_fut => panic!("server switch bypassed session.lock: {res:?}"),
        () = tokio::time::sleep(Duration::from_millis(100)) => true,
    };
    assert!(waited);
    assert!(virtual_start.elapsed() >= Duration::from_millis(100));

    // Finish the in-flight cursor commit and release the lock.
    let _ = store.adopt_newer(&lock, &mut listener_state).unwrap();
    listener_state.event_cursor = Some(EventSeq(10));
    store.persist(&lock, &listener_state).unwrap();
    drop(lock);

    server_fut.await.unwrap();
    let final_state = store.load().unwrap();
    assert_eq!(final_state.server_url, new_url);
    assert!(final_state.session.is_none());
    assert!(final_state.event_cursor.is_none());
    let _ = fs::remove_dir_all(dir);
}

#[tokio::test]
async fn login_waits_for_session_lock_and_survives_concurrent_cursor_commit() {
    use crate::{args::Command, commands::execute};

    let (http_sent_tx, http_sent_rx) = tokio::sync::oneshot::channel();
    let http_sent_tx = Arc::new(Mutex::new(Some(http_sent_tx)));
    let new_user = "019b0000-0000-7000-8000-000000000011";
    let new_device = "019b0000-0000-7000-8000-000000000021";
    let new_session = "019b0000-0000-7000-8000-000000000031";
    let (url, thread) = start_server(1, move |_idx, info| {
        assert!(!info.is_ws_upgrade);
        assert_eq!(info.path_and_query, "/v1/auth/login");
        if let Some(tx) = http_sent_tx.lock().unwrap().take() {
            let _ = tx.send(());
        }
        ServerAction::Http {
            status: 200,
            body: json!({
                "access_token": "new-access",
                "refresh_token": "new-refresh",
                "user_id": new_user,
                "device_id": new_device,
                "session_id": new_session,
                "access_expires_at": "2099-12-08T00:00:00Z"
            })
            .to_string(),
        }
    });

    let dir = scratch_dir("login-lock-race");
    let _ = fs::remove_dir_all(&dir);
    let store = Store { dir: dir.clone() };
    let mut initial = test_state(url);
    initial.event_cursor = Some(EventSeq(5));
    let setup_lock = store.lock().await.unwrap();
    store.persist(&setup_lock, &initial).unwrap();
    drop(setup_lock);

    let lock = store.lock().await.unwrap();
    let mut listener_state = store.load().unwrap();
    let mut login_state = store.load().unwrap();

    let mut login_fut = Box::pin(execute(
        Command::Login("bob".into()),
        Some("pw".into()),
        &store,
        &mut login_state,
    ));

    // Drive login_fut until the fake HTTP server has received and answered /v1/auth/login.
    let mut sent_rx = Some(http_sent_rx);
    let mut got_http = false;
    while !got_http {
        tokio::select! {
            biased;
            res = &mut login_fut => panic!("login bypassed session.lock before lock release: {res:?}"),
            _ = async { sent_rx.as_mut().unwrap().await.unwrap() } => {
                got_http = true;
            }
        }
    }

    tokio::time::pause();
    let waited = tokio::select! {
        biased;
        res = &mut login_fut => panic!("login persisted while session.lock was held: {res:?}"),
        () = tokio::time::sleep(Duration::from_millis(100)) => true,
    };
    assert!(waited);

    // Finish the held cursor commit, then drop the lock.
    let _ = store.adopt_newer(&lock, &mut listener_state).unwrap();
    listener_state.event_cursor = Some(EventSeq(10));
    store.persist(&lock, &listener_state).unwrap();
    drop(lock);

    login_fut.await.unwrap();
    thread.join().unwrap();
    let final_state = store.load().unwrap();
    assert_eq!(
        final_state.session.as_ref().unwrap().refresh_token,
        "new-refresh"
    );
    assert!(final_state.event_cursor.is_none());
    let _ = fs::remove_dir_all(dir);
}

#[tokio::test]
async fn delayed_login_does_not_overwrite_concurrent_server_switch_or_newer_login() {
    use crate::{args::Command, commands::execute};

    for case in ["server-switch", "newer-login"] {
        let (req_tx, req_rx) = tokio::sync::oneshot::channel();
        let (release_tx, release_rx) = std::sync::mpsc::channel::<()>();
        let req_tx = Arc::new(Mutex::new(Some(req_tx)));
        let release_rx = Arc::new(Mutex::new(release_rx));

        let steps = if case == "newer-login" { 2 } else { 1 };
        let (url, thread) = start_server(steps, move |idx, info| {
            assert!(!info.is_ws_upgrade);
            assert_eq!(info.path_and_query, "/v1/auth/login");
            if idx == 0 {
                if let Some(tx) = req_tx.lock().unwrap().take() {
                    let _ = tx.send(());
                }
                release_rx.lock().unwrap().recv().unwrap();
                ServerAction::Http {
                    status: 200,
                    body: json!({
                        "access_token": "stale-access",
                        "refresh_token": "stale-refresh",
                        "user_id": "019b0000-0000-7000-8000-000000000010",
                        "device_id": "019b0000-0000-7000-8000-000000000020",
                        "session_id": "019b0000-0000-7000-8000-000000000031",
                        "access_expires_at": "2099-12-08T00:00:00Z"
                    })
                    .to_string(),
                }
            } else {
                ServerAction::Http {
                    status: 200,
                    body: json!({
                        "access_token": "newer-access",
                        "refresh_token": "newer-refresh",
                        "user_id": "019b0000-0000-7000-8000-000000000011",
                        "device_id": "019b0000-0000-7000-8000-000000000022",
                        "session_id": "019b0000-0000-7000-8000-000000000032",
                        "access_expires_at": "2099-12-08T00:00:00Z"
                    })
                    .to_string(),
                }
            }
        });

        let dir = scratch_dir(&format!("delayed-login-{case}"));
        let _ = fs::remove_dir_all(&dir);
        let store = Store { dir: dir.clone() };
        let initial = State {
            server_url: url.clone(),
            session: None,
            event_cursor: None,
        };
        let setup_lock = store.lock().await.unwrap();
        store.persist(&setup_lock, &initial).unwrap();
        drop(setup_lock);

        let mut stale_login_state = store.load().unwrap();
        let mut stale_fut = Box::pin(execute(
            Command::Login("alice".into()),
            Some("pw".into()),
            &store,
            &mut stale_login_state,
        ));

        let mut req_rx = Some(req_rx);
        let mut seen = false;
        while !seen {
            tokio::select! {
                biased;
                res = &mut stale_fut => panic!("unexpected early completion: {res:?}"),
                _ = async { req_rx.as_mut().unwrap().await.unwrap() } => seen = true,
            }
        }

        let mut other_state = store.load().unwrap();
        if case == "server-switch" {
            execute(
                Command::Server("http://127.0.0.1:9099".into()),
                None,
                &store,
                &mut other_state,
            )
            .await
            .unwrap();
        } else {
            execute(
                Command::Login("bob".into()),
                Some("pw".into()),
                &store,
                &mut other_state,
            )
            .await
            .unwrap();
        }

        release_tx.send(()).unwrap();
        let err = stale_fut.await.unwrap_err();
        assert!(matches!(err, Error::SessionChanged));
        assert!(stale_login_state.session.is_none());

        thread.join().unwrap();
        let disk = store.load().unwrap();
        if case == "server-switch" {
            assert_eq!(disk.server_url, "http://127.0.0.1:9099");
            assert!(disk.session.is_none());
        } else {
            assert_eq!(disk.server_url, url);
            assert_eq!(disk.session.unwrap().refresh_token, "newer-refresh");
        }
        let _ = fs::remove_dir_all(dir);
    }
}

#[tokio::test]
async fn clear_session_after_switch_to_sessionless_server_preserves_new_url() {
    use crate::{args::Command, commands::execute};

    let dir = scratch_dir("clear-after-switch");
    let _ = fs::remove_dir_all(&dir);
    let store = Store { dir: dir.clone() };
    let old_url = "http://127.0.0.1:8080".to_owned();
    let new_url = "http://127.0.0.1:9091".to_owned();

    let mut initial = test_state(old_url);
    initial.event_cursor = Some(EventSeq(15));
    let setup_lock = store.lock().await.unwrap();
    store.persist(&setup_lock, &initial).unwrap();
    drop(setup_lock);

    let mut listener_state = store.load().unwrap();
    let mut switch_state = store.load().unwrap();
    execute(
        Command::Server(new_url.clone()),
        None,
        &store,
        &mut switch_state,
    )
    .await
    .unwrap();

    clear_session(&store, &mut listener_state).await.unwrap();
    assert!(listener_state.session.is_none());
    assert!(listener_state.event_cursor.is_none());

    let disk = store.load().unwrap();
    assert_eq!(disk.server_url, new_url);
    assert!(disk.session.is_none());
    assert!(disk.event_cursor.is_none());
    let _ = fs::remove_dir_all(dir);
}

#[tokio::test]
async fn renew_stale_process_after_newer_cursor_retains_on_disk_cursor() {
    let (url, thread) = start_server(1, |_idx, info| {
        assert!(!info.is_ws_upgrade);
        assert_eq!(info.path_and_query, "/v1/auth/refresh");
        ServerAction::Http {
            status: 200,
            body: json!({
                "access_token": "rotated-access",
                "refresh_token": "rotated-refresh",
                "access_expires_at": "2099-12-08T00:00:00Z"
            })
            .to_string(),
        }
    });

    let dir = scratch_dir("renew-cursor-retain");
    let _ = fs::remove_dir_all(&dir);
    let store = Store { dir: dir.clone() };
    let mut initial = test_state(url.clone());
    initial.event_cursor = Some(EventSeq(5));
    let setup_lock = store.lock().await.unwrap();
    store.persist(&setup_lock, &initial).unwrap();
    drop(setup_lock);

    let mut stale_state = store.load().unwrap();
    let mut listener_state = store.load().unwrap();
    store
        .commit_cursor(&mut listener_state, EventSeq(42))
        .await
        .unwrap();

    let api = ApiClient::new(url).unwrap();
    renew(&api, &store, &mut stale_state, Renewal::Always)
        .await
        .unwrap();
    thread.join().unwrap();

    assert_eq!(stale_state.event_cursor, Some(EventSeq(42)));
    let disk = store.load().unwrap();
    assert_eq!(disk.event_cursor, Some(EventSeq(42)));
    assert_eq!(disk.session.unwrap().refresh_token, "rotated-refresh");
    let _ = fs::remove_dir_all(dir);
}

#[tokio::test]
async fn in_band_renewal_waits_full_retry_delay_after_slow_transient_failure() {
    struct SlowTransientRenewer {
        attempt: usize,
        attempt1_done_tx: Option<tokio::sync::oneshot::Sender<Instant>>,
        attempt2_tx: tokio::sync::mpsc::UnboundedSender<Instant>,
    }

    impl InBandRenewer for SlowTransientRenewer {
        async fn renew_in_band(&mut self, _state: &mut State) -> Result<bool, Error> {
            self.attempt += 1;
            if self.attempt == 1 {
                tokio::time::sleep(RENEW_RETRY + Duration::from_secs(2)).await;
                if let Some(tx) = self.attempt1_done_tx.take() {
                    let _ = tx.send(Instant::now());
                }
                Ok(true)
            } else {
                let _ = self.attempt2_tx.send(Instant::now());
                Ok(false)
            }
        }
    }

    // Fake WS server that simply holds the socket open while drive_with runs.
    let (ws_url, ws_thread) = start_server(1, |_idx, info| {
        assert!(info.is_ws_upgrade);
        ServerAction::Ws(Box::new(|mut conn| {
            let _ = conn.recv();
        }))
    });

    let dir = scratch_dir("renew-retry-virtual-time");
    let _ = fs::remove_dir_all(&dir);
    let store = Store { dir: dir.clone() };
    let mut state = test_state(ws_url.clone());
    // Already expired so renewal_deadline triggers immediately on entry to drive_with().
    state.session.as_mut().unwrap().access_expires_at = "2000-01-01T00:00:00Z".into();
    let setup_lock = store.lock().await.unwrap();
    store.persist(&setup_lock, &state).unwrap();
    drop(setup_lock);

    let (sender, mut receiver) = WsClient::connect(&ws_url, "test-access").await.unwrap();
    let api = ApiClient::new(ws_url).unwrap();

    // Pause Tokio time after WS TCP setup so virtual time drives the retry loop cleanly.
    tokio::time::pause();

    let (attempt1_done_tx, attempt1_done_rx) = tokio::sync::oneshot::channel();
    let (attempt2_tx, mut attempt2_rx) = tokio::sync::mpsc::unbounded_channel();

    let drive_task = tokio::spawn(async move {
        let mut cursor = EventSeq(0);
        let mut flags = Flags::default();
        let mut shutdown = Shutdown::new().await;
        let mut conn = Connection {
            api: &api,
            store: &store,
            sender: &sender,
            receiver: &mut receiver,
            schedule: fast_schedule(),
            shutdown: &mut shutdown,
        };
        let mut renewer = SlowTransientRenewer {
            attempt: 0,
            attempt1_done_tx: Some(attempt1_done_tx),
            attempt2_tx,
        };
        let res = conn
            .drive_with(&mut state, &mut cursor, &mut flags, &mut renewer)
            .await;
        let _ = sender.close().await;
        receiver.close().await;
        res
    });

    let returned_at = attempt1_done_rx.await.unwrap();
    tokio::task::yield_now().await;

    tokio::time::sleep(RENEW_RETRY - Duration::from_millis(1)).await;
    assert!(
        attempt2_rx.try_recv().is_err(),
        "second renewal started before a full RENEW_RETRY delay"
    );

    let second_at = attempt2_rx.recv().await.unwrap();
    assert!(second_at.duration_since(returned_at) >= RENEW_RETRY);

    let drive_res = drive_task.await.unwrap();
    assert!(matches!(drive_res, Ok(ListenStep::TransientDrop)));
    ws_thread.join().unwrap();
    let _ = fs::remove_dir_all(dir);
}

/// Finding 6: repeated transient refresh failures exhaust the bounded reconnect backoff.
#[tokio::test]
async fn listen_transient_refresh_failures_exhaust_five_backoff_attempts() {
    let refreshes = Arc::new(AtomicUsize::new(0));
    let refreshes_srv = Arc::clone(&refreshes);
    // 1 initial WS close(4001) + 1 initial failed refresh + 5 retried refreshes = 7.
    let (url, thread) = start_server(7, move |idx, info| {
        if idx == 0 {
            assert!(info.is_ws_upgrade);
            return ServerAction::Ws(Box::new(|mut conn| {
                let _ = conn.recv();
                conn.send_close(4001);
                let _ = conn.recv();
            }));
        }
        assert!(!info.is_ws_upgrade);
        assert_eq!(info.path_and_query, "/v1/auth/refresh");
        refreshes_srv.fetch_add(1, Ordering::SeqCst);
        ServerAction::Http {
            status: 503,
            body: json!({"code": "internal", "message": "unavailable"}).to_string(),
        }
    });

    let dir = scratch_dir("refresh-transient-exhaust");
    let _ = fs::remove_dir_all(&dir);
    let store = Store { dir: dir.clone() };
    let mut state = test_state(url.clone());
    let setup_lock = store.lock().await.unwrap();
    store.persist(&setup_lock, &state).unwrap();
    drop(setup_lock);
    let api = ApiClient::new(url).unwrap();

    let err = listen_with_schedule(&api, &store, &mut state, None, fast_schedule())
        .await
        .unwrap_err();
    assert!(
        matches!(err, Error::ReconnectExhausted),
        "expected ReconnectExhausted, got {err:?}"
    );
    thread.join().unwrap();
    assert_eq!(refreshes.load(Ordering::SeqCst), 6);
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn formats_contact_changed_event_line() {
    let conversation_id = "019b0000-0000-7000-8000-000000000100".parse().unwrap();
    let event = Event {
        event_seq: EventSeq(7),
        event_type: EventType::ContactChanged,
        conversation_id,
        message_id: None,
        sequence_number: None,
        actor_id: None,
    };
    assert_eq!(
        format_event_line(&event),
        format!("event\t7\tcontact.changed\t{conversation_id}\t#-")
    );
}
