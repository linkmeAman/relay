//! Snapshot attempt limit (`ADR-056` item 5) and event gaps (`PRO-037`) of `relay listen`.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::{
    collections::VecDeque,
    fs,
    path::PathBuf,
    sync::{Arc, Mutex},
};

use serde_json::{Value, json};

use super::{
    tests::{fast_schedule, scratch_dir, test_state},
    *,
};
use crate::ws_support::{ServerAction, ServerHandle, WsConn, WsMsg, start_stoppable_server};

const CHAT: &str = "019b0000-0000-7000-8000-000000000100";
const LIST: &str = "/v1/conversations";

/// One step of a scripted server connection.
enum Step {
    /// The client says `sync.hello` from this cursor.
    Hello(u64),
    /// The server sends this frame.
    Send(Value),
    /// The client acknowledges this cursor.
    Ack(u64),
}
use Step::{Ack, Hello, Send};

fn frame(kind: &str, payload: Value) -> Step {
    Send(json!({"version": 1, "type": kind, "payload": payload}))
}

fn reset(head: u64) -> Step {
    frame("sync.reset_required", json!({"head": head}))
}

fn headless_reset() -> Step {
    frame("sync.reset_required", json!({}))
}

fn caught_up(head: u64) -> Step {
    frame("sync.caught_up", json!({"head": head}))
}

fn event(event_seq: u64, event_type: &str) -> Step {
    frame(
        "event",
        json!({
            "event_seq": event_seq, "event_type": event_type, "conversation_id": CHAT,
            "message_id": "019b0000-0000-7000-8000-000000000200", "sequence_number": 10
        }),
    )
}

fn empty_list() -> (u16, Value) {
    (200, json!({"conversations": []}))
}

fn failure(status: u16, code: &str) -> (u16, Value) {
    (status, json!({"code": code, "message": "test"}))
}

fn recv_payload(conn: &mut WsConn, kind: &str) -> Value {
    let Some(WsMsg::Text(raw)) = conn.recv() else {
        panic!("expected {kind}");
    };
    let mut value: Value = serde_json::from_str(&raw).unwrap();
    assert_eq!(value["type"], kind);
    value["payload"].take()
}

/// Plays `steps`, then requires that the client closes without sending another frame.
fn play(mut conn: WsConn, steps: Vec<Step>) {
    for step in steps {
        match step {
            Hello(cursor) => {
                let hello = recv_payload(&mut conn, "sync.hello");
                assert_eq!(hello["cursor"], cursor);
                assert_eq!(hello["whole_author_parked"], true);
            }
            Send(value) => conn.send_json(&value),
            Ack(cursor) => assert_eq!(recv_payload(&mut conn, "sync.ack")["cursor"], cursor),
        }
    }
    assert!(!matches!(conn.recv(), Some(WsMsg::Text(_))));
}

/// A signed-in listener against a server that plays one script per WebSocket and answers
/// HTTP requests in order. Anything beyond the script fails the test.
struct Fixture {
    dir: PathBuf,
    store: Store,
    state: State,
    api: ApiClient,
    requests: Arc<Mutex<Vec<String>>>,
    server: ServerHandle,
}

impl Fixture {
    async fn new(
        name: &str,
        saved_cursor: u64,
        sockets: Vec<Vec<Step>>,
        replies: Vec<(u16, Value)>,
    ) -> Self {
        let requests = Arc::new(Mutex::new(Vec::new()));
        let seen = Arc::clone(&requests);
        let sockets = Mutex::new(VecDeque::from(sockets));
        let replies = Mutex::new(VecDeque::from(replies));
        let (url, server) = start_stoppable_server(32, move |_idx, info| {
            if info.is_ws_upgrade {
                let steps = sockets.lock().unwrap().pop_front();
                let steps = steps.expect("unexpected connection");
                return ServerAction::Ws(Box::new(move |conn| play(conn, steps)));
            }
            seen.lock().unwrap().push(info.path_and_query);
            let reply = replies.lock().unwrap().pop_front();
            let (status, body) = reply.expect("unexpected HTTP request");
            ServerAction::Http {
                status,
                body: body.to_string(),
            }
        });
        let dir = scratch_dir(name);
        let _ = fs::remove_dir_all(&dir);
        let store = Store { dir: dir.clone() };
        let mut state = test_state(url.clone());
        state.event_cursor = Some(EventSeq(saved_cursor));
        let lock = store.lock().await.unwrap();
        store.persist(&lock, &state).unwrap();
        drop(lock);
        Self {
            dir,
            store,
            state,
            api: ApiClient::new(url).unwrap(),
            requests,
            server,
        }
    }

    async fn listen(&mut self, explicit_cursor: Option<u64>) -> Error {
        tokio::time::timeout(
            Duration::from_secs(10),
            listen_with_schedule(
                &self.api,
                &self.store,
                &mut self.state,
                explicit_cursor.map(EventSeq),
                fast_schedule(),
            ),
        )
        .await
        .expect("listen must stop")
        .unwrap_err()
    }

    /// Checks the saved cursor, that the session is kept, and every HTTP request made.
    fn finish(self, cursor: u64, requests: &[&str]) {
        self.server.shutdown();
        let saved = self.store.load().unwrap();
        assert_eq!(saved.event_cursor, Some(EventSeq(cursor)));
        assert!(saved.session.is_some());
        assert_eq!(*self.requests.lock().unwrap(), requests);
        let _ = fs::remove_dir_all(self.dir);
    }
}

#[tokio::test]
async fn failed_snapshots_count_and_the_third_reset_starts_nothing() {
    let list = json!({"conversations": [{
        "id": CHAT, "kind": "direct",
        "peer": {"user_id": "019b0000-0000-7000-8000-000000000011", "handle": "bob"},
        "last_sequence": 10, "created_at": "2026-12-08T12:00:00Z"
    }]});
    // With and without a head, the third request ends in the same error.
    for (name, third) in [
        ("budget-failed", reset(70)),
        ("budget-failed-headless", headless_reset()),
    ] {
        let mut fixture = Fixture::new(
            name,
            5,
            vec![
                vec![Hello(5), reset(50)],
                vec![Hello(5), reset(60)],
                vec![Hello(5), third],
            ],
            vec![
                failure(500, "internal"),
                (200, list.clone()),
                failure(500, "internal"),
            ],
        )
        .await;
        assert!(matches!(fixture.listen(None).await, Error::ResetLoop));
        let history = format!("{LIST}/{CHAT}/messages?limit=50");
        fixture.finish(5, &[LIST, LIST, &history]);
    }
}

#[tokio::test]
async fn unauthorized_snapshots_count_and_a_refresh_does_not_refill() {
    let refreshed = |n: u32| {
        let body = json!({
            "access_token": format!("access-{n}"), "refresh_token": format!("refresh-{n}"),
            "access_expires_at": "2099-12-08T00:00:00Z"
        });
        (200, body)
    };
    let mut fixture = Fixture::new(
        "budget-401",
        5,
        vec![
            vec![Hello(5), reset(50)],
            vec![Hello(5), reset(50)],
            vec![Hello(5), reset(50)],
        ],
        vec![
            failure(401, "unauthorized"),
            refreshed(1),
            failure(401, "unauthorized"),
            refreshed(2),
        ],
    )
    .await;
    assert!(matches!(fixture.listen(None).await, Error::ResetLoop));
    const REFRESH: &str = "/v1/auth/refresh";
    fixture.finish(5, &[LIST, REFRESH, LIST, REFRESH]);
}

#[tokio::test]
async fn caught_up_and_snapshot_cursors_do_not_refill_the_budget() {
    let mut fixture = Fixture::new(
        "budget-caught-up",
        5,
        vec![
            vec![Hello(5), reset(50)],
            vec![Hello(50), caught_up(50), reset(60)],
            vec![Hello(60), caught_up(60), reset(70)],
        ],
        vec![empty_list(), empty_list()],
    )
    .await;
    assert!(matches!(fixture.listen(None).await, Error::ResetLoop));
    fixture.finish(60, &[LIST; 2]);
}

#[tokio::test]
async fn a_saved_contiguous_event_allows_two_more_attempts() {
    let mut fixture = Fixture::new(
        "budget-progress",
        5,
        vec![
            vec![Hello(5), reset(50)],
            vec![Hello(50), reset(60)],
            vec![Hello(60), event(61, "future.type"), Ack(61), reset(70)],
            vec![Hello(70), reset(80)],
            vec![Hello(80), reset(90)],
        ],
        vec![empty_list(), empty_list(), empty_list(), empty_list()],
    )
    .await;
    assert!(matches!(fixture.listen(None).await, Error::ResetLoop));
    fixture.finish(80, &[LIST; 4]);
}

/// `PRO-037`: the events are `message.new`, so applying one would also fetch its body.
#[tokio::test]
async fn gap_duplicate_and_lower_events_are_discarded_and_do_not_refill() {
    let mut fixture = Fixture::new(
        "budget-gap",
        5,
        vec![
            vec![Hello(5), reset(50)],
            vec![Hello(50), reset(60)],
            vec![Hello(60), event(62, "message.new")],
            vec![Hello(60), event(60, "message.new")],
            vec![Hello(60), event(59, "message.new")],
            vec![Hello(60), reset(70)],
        ],
        vec![empty_list(), empty_list()],
    )
    .await;
    assert!(matches!(fixture.listen(None).await, Error::ResetLoop));
    fixture.finish(60, &[LIST; 2]);
}

/// `relay listen 5` with 100 saved: event 6 follows the listener's cursor, but the saved
/// cursor did not rise.
#[tokio::test]
async fn an_event_below_the_saved_cursor_does_not_refill_the_budget() {
    let mut fixture = Fixture::new(
        "budget-explicit-cursor",
        100,
        vec![
            vec![Hello(5), reset(50)],
            vec![Hello(5), reset(50)],
            vec![
                Hello(5),
                event(6, "conversation.created"),
                Ack(6),
                reset(50),
            ],
        ],
        vec![failure(503, "internal"), failure(429, "rate_limited")],
    )
    .await;
    assert!(matches!(fixture.listen(Some(5)).await, Error::ResetLoop));
    fixture.finish(6, &[LIST; 2]);
}

#[tokio::test]
async fn gap_and_nonadvancing_event_leave_the_budget_used() {
    let mut fixture = Fixture::new(
        "budget-direct-invariants",
        100,
        vec![vec![], vec![]],
        vec![],
    )
    .await;
    let url = fixture.state.server_url.clone();
    let (sender, closed) = WsClient::connect(&url, "test-access").await.unwrap();
    closed.close().await;
    let (_open, mut receiver) = WsClient::connect(&url, "test-access").await.unwrap();
    let mut flags = Flags {
        snapshot_attempts: RESET_MAX_ATTEMPTS,
        ..Flags::default()
    };
    let mut cursor = EventSeq(5);
    let mut shutdown = Shutdown::new().await;
    let mut connection = Connection {
        api: &fixture.api,
        store: &fixture.store,
        sender: &sender,
        receiver: &mut receiver,
        schedule: fast_schedule(),
        shutdown: &mut shutdown,
    };
    for (sequence, expected_cursor, saved_cursor) in [(7, 5, 100), (6, 6, 6)] {
        let step = connection
            .apply_event(
                &mut fixture.state,
                &mut cursor,
                &mut flags,
                &Event {
                    event_seq: EventSeq(sequence),
                    event_type: EventType::ConversationCreated,
                    conversation_id: CHAT.parse().unwrap(),
                    message_id: None,
                    sequence_number: None,
                    actor_id: None,
                },
            )
            .await
            .unwrap();
        assert!(matches!(step, Some(ListenStep::TransientDrop)));
        assert_eq!(cursor, EventSeq(expected_cursor));
        assert_eq!(
            fixture.store.load().unwrap().event_cursor,
            Some(EventSeq(saved_cursor))
        );
        assert_eq!(flags.snapshot_attempts, RESET_MAX_ATTEMPTS);
    }
    receiver.close().await;
    fixture.finish(6, &[]);
}

#[tokio::test]
async fn a_headless_reset_within_the_budget_asks_for_a_server_upgrade() {
    let mut fixture = Fixture::new(
        "budget-headless",
        5,
        vec![vec![Hello(5), reset(50)], vec![Hello(5), headless_reset()]],
        vec![failure(500, "internal")],
    )
    .await;
    let error = fixture.listen(None).await;
    assert!(matches!(error, Error::ResetNeedsServerUpgrade));
    fixture.finish(5, &[LIST]);

    let mut flags = Flags::default();
    assert!(flags.start_snapshot(None).is_err());
    assert_eq!(flags.snapshot_attempts, 0, "a headless reset is no attempt");
}

#[tokio::test]
async fn the_budget_refills_when_the_cursor_is_saved_even_if_the_ack_fails() {
    let mut fixture = Fixture::new("budget-ack-fails", 5, vec![vec![], vec![]], vec![]).await;
    let url = fixture.state.server_url.clone();
    let (sender, closed) = WsClient::connect(&url, "test-access").await.unwrap();
    closed.close().await;
    let ack = SyncAck {
        cursor: EventSeq(5),
    };
    assert!(sender.send_sync_ack(ack).await.is_err());
    let (_open, mut receiver) = WsClient::connect(&url, "test-access").await.unwrap();

    let mut flags = Flags {
        snapshot_attempts: RESET_MAX_ATTEMPTS,
        ..Flags::default()
    };
    let mut cursor = EventSeq(5);
    let step = Connection {
        api: &fixture.api,
        store: &fixture.store,
        sender: &sender,
        receiver: &mut receiver,
        schedule: fast_schedule(),
        shutdown: &mut Shutdown::new().await,
    }
    .apply_event(
        &mut fixture.state,
        &mut cursor,
        &mut flags,
        &Event {
            event_seq: EventSeq(6),
            event_type: EventType::ConversationCreated,
            conversation_id: CHAT.parse().unwrap(),
            message_id: None,
            sequence_number: None,
            actor_id: None,
        },
    )
    .await
    .unwrap();
    assert!(matches!(step, Some(ListenStep::TransientDrop)));
    assert_eq!(flags.snapshot_attempts, 0);
    receiver.close().await;
    fixture.finish(6, &[]);
}
