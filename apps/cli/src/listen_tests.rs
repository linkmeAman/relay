#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use crate::ws_support::{ServerAction, WsMsg, start_server};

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

fn test_state(server_url: String) -> State {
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
        }),
        event_cursor: None,
    }
}

fn fast_schedule() -> ReconnectSchedule {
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
    // WS, HISTORY_MAX_ATTEMPTS failing history reads, the reconnect, then the `GET /v1/me`
    // that confirms the final `4002` is a real revocation.
    let (url, thread) = start_server(last + 2, move |idx, info| {
        if idx == last + 1 {
            assert!(!info.is_ws_upgrade);
            assert_eq!(info.path_and_query, "/v1/me");
            return ServerAction::Http {
                status: 401,
                body: json!({"code": "unauthorized", "message": "revoked"}).to_string(),
            };
        }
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
