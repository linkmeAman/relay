#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

//! `relay listen` recovery paths: history retries (E3), snapshot reset (E1, `ADR-029`),
//! cross-process session updates (E2) and in-band renewal (E4, `ADR-017`).

#[path = "support/cli.rs"]
mod cli_support;
#[path = "support/ws.rs"]
mod ws_support;

use std::{
    sync::{Arc, Mutex, mpsc},
    time::Duration,
};

use cli_support::{
    CONVERSATION, Cli, DEVICE, MESSAGE, SESSION, USER, assert_no_secrets, rfc3339_in, send_sigint,
    stdout_lines,
};
use serde_json::{Value, json};
use ws_support::{RequestInfo, ServerAction, WsConn, WsMsg, start_server};

const PEER: &str = "019b0000-0000-7000-8000-000000000011";
const WAIT: Duration = Duration::from_secs(10);

fn event(event_seq: u64, event_type: &str, sequence_number: u64) -> Value {
    json!({"version": 1, "type": "event", "payload": {
        "event_seq": event_seq, "event_type": event_type,
        "conversation_id": CONVERSATION, "message_id": MESSAGE,
        "sequence_number": sequence_number
    }})
}

fn message(seq: u64, sender: &str, body: &str, created_at: &str) -> Value {
    json!({
        "id": MESSAGE, "sequence_number": seq, "sender_id": sender,
        "sender_device_id": DEVICE, "client_message_id": SESSION,
        "content_type": "text/plain", "body": body,
        "created_at": created_at, "parked": false
    })
}

fn http(status: u16, body: Value) -> ServerAction {
    ServerAction::Http {
        status,
        body: body.to_string(),
    }
}

fn recv_json(conn: &mut WsConn) -> Value {
    let Some(WsMsg::Text(raw)) = conn.recv() else {
        panic!("expected a text frame");
    };
    serde_json::from_str(&raw).unwrap()
}

/// Collects every text frame the client sends until it closes the socket.
fn drain_text(conn: &mut WsConn) -> Vec<String> {
    let mut frames = Vec::new();
    while let Some(WsMsg::Text(text)) = conn.recv() {
        frames.push(text);
    }
    frames
}

fn refresh_reply(info: &RequestInfo, presented: &str, access: &str, refresh: &str) -> ServerAction {
    assert!(!info.is_ws_upgrade);
    assert_eq!(info.method, "POST");
    assert_eq!(info.path_and_query, "/v1/auth/refresh");
    assert_eq!(info.body, json!({"refresh_token": presented}));
    http(
        200,
        json!({
            "access_token": access,
            "refresh_token": refresh,
            "access_expires_at": "2099-12-08T00:00:00Z"
        }),
    )
}

/// Reads stdout lines until `last` (inclusive), failing if the listener stalls.
fn lines_until(lines: &mpsc::Receiver<String>, last: &str) -> Vec<String> {
    let mut seen = Vec::new();
    loop {
        let line = lines
            .recv_timeout(WAIT)
            .unwrap_or_else(|_| panic!("listener stalled; output so far: {seen:?}"));
        let done = line == last;
        seen.push(line);
        if done {
            return seen;
        }
    }
}

/// Stops a running listener with Ctrl-C and checks it exits cleanly without leaking secrets.
fn stop(mut child: std::process::Child) {
    send_sigint(&child);
    let status = child.wait().unwrap();
    let mut stderr = Vec::new();
    std::io::Read::read_to_end(&mut child.stderr.take().unwrap(), &mut stderr).unwrap();
    assert_no_secrets(&[], &stderr);
    assert!(status.success(), "{}", String::from_utf8_lossy(&stderr));
}

#[test]
fn listen_retries_failed_history_before_display_and_ack() {
    let (ack_tx, ack_rx) = mpsc::channel();
    let (url, server) = start_server(3, move |idx, _info| match idx {
        0 => {
            let ack_tx = ack_tx.clone();
            ServerAction::Ws(Box::new(move |mut conn| {
                let _ = conn.recv();
                conn.send_json(&event(1, "message.new", 10));
                ack_tx.send(recv_json(&mut conn)).unwrap();
                assert!(drain_text(&mut conn).is_empty());
            }))
        }
        1 => http(
            500,
            json!({"code": "internal", "message": "secret-server-message"}),
        ),
        2 => http(
            200,
            json!({"messages": [message(10, USER, "recovered", "2026-12-09T00:00:00Z")]}),
        ),
        _ => panic!("unexpected connection"),
    });
    let cli = Cli::new("listen-retry-history");
    cli.configure(&url, None);
    let mut child = cli.spawn(&["listen"], None);
    let lines = stdout_lines(&mut child);
    let out = lines_until(&lines, "  me: recovered");
    assert_eq!(
        out,
        [
            format!("event\t1\tmessage.new\t{CONVERSATION}\t#10"),
            "  me: recovered".into()
        ]
    );
    let ack = ack_rx.recv_timeout(WAIT).unwrap();
    assert_eq!(ack["type"], "sync.ack");
    assert_eq!(ack["payload"]["cursor"], 1);
    assert_eq!(cli.state()["event_cursor"], 1);
    stop(child);
    server.join().unwrap();
}

/// E3: a permanent history failure stops the listener before the event is shown, saved or
/// acknowledged, so the server replays it to the next `listen`.
#[test]
fn listen_stops_without_ack_when_history_reports_not_found() {
    let (frames_tx, frames_rx) = mpsc::channel();
    let (url, server) = start_server(2, move |idx, _info| match idx {
        0 => {
            let frames_tx = frames_tx.clone();
            ServerAction::Ws(Box::new(move |mut conn| {
                let _ = conn.recv();
                conn.send_json(&event(1, "message.new", 10));
                frames_tx.send(drain_text(&mut conn)).unwrap();
            }))
        }
        1 => http(
            404,
            json!({"code": "not_found", "message": "secret-server-message"}),
        ),
        _ => panic!("unexpected connection {idx}"),
    });
    let cli = Cli::new("listen-history-404");
    cli.configure(&url, Some(0));
    let output = cli.run(&["listen"], None);
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stdout).is_empty());
    assert!(String::from_utf8_lossy(&output.stderr).contains("not_found"));
    assert!(frames_rx.recv_timeout(WAIT).unwrap().is_empty());
    assert_eq!(cli.state()["event_cursor"], 0);
    assert_eq!(cli.state()["session"]["refresh_token"], "test-refresh");
    server.join().unwrap();
}

/// E3: `401` from history takes the refresh path; the unacknowledged event is replayed on
/// the new connection and only then shown and acknowledged.
#[test]
fn listen_refreshes_on_history_401_and_acks_the_replayed_event() {
    let (frames_tx, frames_rx) = mpsc::channel();
    let (url, server) = start_server(5, move |idx, info| match idx {
        0 => {
            let frames_tx = frames_tx.clone();
            ServerAction::Ws(Box::new(move |mut conn| {
                let _ = conn.recv();
                conn.send_json(&event(1, "message.new", 10));
                frames_tx.send(drain_text(&mut conn)).unwrap();
            }))
        }
        1 => http(401, json!({"code": "unauthorized", "message": "expired"})),
        2 => refresh_reply(&info, "test-refresh", "rotated-access", "rotated-refresh"),
        3 => {
            assert_eq!(info.authorization.as_deref(), Some("Bearer rotated-access"));
            let frames_tx = frames_tx.clone();
            ServerAction::Ws(Box::new(move |mut conn| {
                assert_eq!(recv_json(&mut conn)["payload"]["cursor"], 0);
                conn.send_json(&event(1, "message.new", 10));
                frames_tx.send(drain_text(&mut conn)).unwrap();
            }))
        }
        4 => {
            assert_eq!(info.authorization.as_deref(), Some("Bearer rotated-access"));
            http(
                200,
                json!({"messages": [message(10, PEER, "after refresh", "2026-12-09T00:00:00Z")]}),
            )
        }
        _ => panic!("unexpected connection {idx}"),
    });
    let cli = Cli::new("listen-history-401");
    cli.configure(&url, None);
    let mut child = cli.spawn(&["listen"], None);
    let lines = stdout_lines(&mut child);
    let out = lines_until(&lines, "  them: after refresh");
    assert_eq!(
        out,
        [
            format!("event\t1\tmessage.new\t{CONVERSATION}\t#10"),
            "  them: after refresh".into()
        ]
    );
    assert!(frames_rx.recv_timeout(WAIT).unwrap().is_empty());
    stop(child);
    let replayed = frames_rx.recv_timeout(WAIT).unwrap();
    assert_eq!(replayed.len(), 1);
    let ack: Value = serde_json::from_str(&replayed[0]).unwrap();
    assert_eq!(ack["type"], "sync.ack");
    assert_eq!(ack["payload"]["cursor"], 1);
    assert_eq!(cli.state()["event_cursor"], 1);
    assert_eq!(cli.state()["session"]["refresh_token"], "rotated-refresh");
    server.join().unwrap();
}

/// E1: `sync.reset_required` with a head fetches the snapshot, stores exactly that head,
/// resumes `sync.hello` from it and keeps listening.
fn reset_with_head_resumes_from_head(name: &str, old_cursor: u64, head: u64) {
    let (url, server) = start_server(4, move |idx, info| match idx {
        0 => ServerAction::Ws(Box::new(move |mut conn| {
            assert_eq!(recv_json(&mut conn)["payload"]["cursor"], old_cursor);
            conn.send_json(&json!({
                "version": 1, "type": "sync.reset_required", "payload": {"head": head}
            }));
            let _ = drain_text(&mut conn);
        })),
        1 => {
            assert!(!info.is_ws_upgrade);
            assert!(info.path_and_query.starts_with("/v1/conversations"));
            assert!(!info.path_and_query.contains("/messages"));
            http(
                200,
                json!({"conversations": [{
                    "id": CONVERSATION, "kind": "direct",
                    "peer": {"user_id": PEER, "handle": "bob"},
                    "last_sequence": 42, "created_at": "2026-12-08T12:00:00Z"
                }]}),
            )
        }
        2 => {
            assert_eq!(
                info.path_and_query,
                format!("/v1/conversations/{CONVERSATION}/messages?limit=50")
            );
            http(
                200,
                json!({"messages": [
                    message(42, USER, "newest", "2026-12-09T00:01:00Z"),
                    message(41, PEER, "older", "2026-12-09T00:00:00Z"),
                ]}),
            )
        }
        3 => {
            assert!(info.is_ws_upgrade);
            ServerAction::Ws(Box::new(move |mut conn| {
                assert_eq!(recv_json(&mut conn)["payload"]["cursor"], head);
                // An event committed after the head replays through normal catch-up.
                conn.send_json(&event(head + 1, "message.delivered", 42));
                assert_eq!(recv_json(&mut conn)["payload"]["cursor"], head + 1);
                conn.send_json(&json!({
                    "version": 1, "type": "sync.caught_up", "payload": {"head": head + 1}
                }));
                let _ = drain_text(&mut conn);
            }))
        }
        _ => panic!("unexpected connection {idx}"),
    });
    let cli = Cli::new(name);
    cli.configure(&url, Some(old_cursor));
    let mut child = cli.spawn(&["listen"], None);
    let lines = stdout_lines(&mut child);
    let caught_up = format!("caught up at {}", head + 1);
    let out = lines_until(&lines, &caught_up);
    assert_eq!(
        out,
        [
            format!("History reset required: showing a snapshot up to event {head}."),
            format!("chat\t{CONVERSATION}\tbob\t42"),
            "  #41\t2026-12-09T00:00:00Z\tthem\tolder".into(),
            "  #42\t2026-12-09T00:01:00Z\tme\tnewest".into(),
            format!("snapshot applied; resuming from event {head}"),
            format!(
                "event\t{}\tmessage.delivered\t{CONVERSATION}\t#42",
                head + 1
            ),
            caught_up,
        ]
    );
    assert_eq!(cli.state()["event_cursor"], head + 1);
    stop(child);
    server.join().unwrap();
}

#[test]
fn listen_reset_with_stale_cursor_applies_snapshot_and_keeps_listening() {
    // More than 1,000 events behind: the server rejects the cursor and advertises its head.
    reset_with_head_resumes_from_head("listen-reset-stale", 5, 1500);
}

#[test]
fn listen_reset_with_cursor_ahead_of_head_resumes_from_the_lower_head() {
    reset_with_head_resumes_from_head("listen-reset-ahead", 5000, 1200);
}

/// E1: a server that sends no head gives no safe resume point (`ADR-029`): keep the saved
/// cursor and session, and say the server needs an upgrade.
#[test]
fn listen_headless_reset_keeps_cursor_and_asks_for_server_upgrade() {
    let (url, server) = start_server(1, |_idx, info| {
        assert!(info.is_ws_upgrade);
        ServerAction::Ws(Box::new(|mut conn| {
            assert_eq!(recv_json(&mut conn)["payload"]["cursor"], 99);
            conn.send_json(&json!({"version": 1, "type": "sync.reset_required", "payload": {}}));
            assert!(drain_text(&mut conn).is_empty());
        }))
    });
    let cli = Cli::new("listen-reset-headless");
    cli.configure(&url, Some(99));
    let output = cli.run(&["listen"], None);
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("upgrade the server"));
    assert_eq!(cli.state()["event_cursor"], 99);
    assert_eq!(cli.state()["session"]["refresh_token"], "test-refresh");
    server.join().unwrap();
}

/// E2: while `listen` runs, `relay refresh` rotates the tokens. The listener's next cursor
/// write keeps the newer pair on disk, adopts it and renews its socket with it.
#[test]
fn listen_adopts_a_session_rotated_by_another_command() {
    let (hello_tx, hello_rx) = mpsc::channel();
    let (go_tx, go_rx) = mpsc::channel::<()>();
    let go_rx = Arc::new(Mutex::new(go_rx));
    let (ack_tx, ack_rx) = mpsc::channel();
    let (renewed_tx, renewed_rx) = mpsc::channel();
    let (url, server) = start_server(2, move |idx, info| match idx {
        0 => {
            let (hello_tx, go_rx) = (hello_tx.clone(), Arc::clone(&go_rx));
            let (ack_tx, renewed_tx) = (ack_tx.clone(), renewed_tx.clone());
            ServerAction::Ws(Box::new(move |mut conn| {
                let _ = conn.recv();
                hello_tx.send(()).unwrap();
                go_rx.lock().unwrap().recv().unwrap();
                conn.send_json(&event(1, "message.delivered", 11));
                ack_tx.send(recv_json(&mut conn)).unwrap();
                renewed_tx.send(recv_json(&mut conn)).unwrap();
                let _ = drain_text(&mut conn);
            }))
        }
        1 => refresh_reply(&info, "test-refresh", "rotated-access", "rotated-refresh"),
        _ => panic!("unexpected connection {idx}"),
    });
    let cli = Cli::new("listen-concurrent-refresh");
    cli.configure(&url, None);
    let child = cli.spawn(&["listen"], None);
    hello_rx.recv_timeout(WAIT).unwrap();
    assert_eq!(cli.ok(&["refresh"], None), "Session refreshed.\n");
    go_tx.send(()).unwrap();
    let ack = ack_rx.recv_timeout(WAIT).unwrap();
    assert_eq!(ack["payload"]["cursor"], 1);
    let saved = cli.state();
    assert_eq!(saved["session"]["refresh_token"], "rotated-refresh");
    assert_eq!(saved["session"]["access_token"], "rotated-access");
    assert_eq!(saved["event_cursor"], 1);
    let renewed = renewed_rx.recv_timeout(WAIT).unwrap();
    assert_eq!(renewed["type"], "auth.refresh");
    assert_eq!(renewed["payload"]["access_token"], "rotated-access");
    stop(child);
    server.join().unwrap();
}

/// E4: the listener rotates its access token before expiry and sends `auth.refresh` on the
/// open socket, so one connection outlives the token it connected with (no `4001` reconnect).
#[test]
fn listen_renews_access_in_band_before_expiry() {
    const LIFETIME: u64 = 4;
    let short_lived = |info: &RequestInfo, presented: &str, access: &str, refresh: &str| {
        assert_eq!(info.path_and_query, "/v1/auth/refresh");
        assert_eq!(info.body, json!({"refresh_token": presented}));
        http(
            200,
            json!({
                "access_token": access,
                "refresh_token": refresh,
                "access_expires_at": rfc3339_in(LIFETIME)
            }),
        )
    };
    let (result_tx, result_rx) = mpsc::channel();
    let (url, server) = start_server(4, move |idx, info| match idx {
        // Startup refreshes: the server only issues four-second access tokens.
        0 => short_lived(&info, "test-refresh", "rotated-access", "rotated-refresh"),
        1 => short_lived(
            &info,
            "rotated-refresh",
            "renewed-access",
            "renewed-refresh",
        ),
        2 => {
            assert_eq!(info.authorization.as_deref(), Some("Bearer renewed-access"));
            let result_tx = result_tx.clone();
            ServerAction::Ws(Box::new(move |mut conn| {
                let expires = std::time::Instant::now() + Duration::from_secs(LIFETIME);
                let _ = conn.recv();
                conn.send_json(&json!({
                    "version": 1, "type": "sync.caught_up", "payload": {"head": 0}
                }));
                // Like the real server: no auth.refresh by expiry plus grace means 4001.
                conn.set_read_timeout(Duration::from_secs(LIFETIME + 1));
                let Some(WsMsg::Text(raw)) = conn.recv() else {
                    conn.send_close(4001);
                    result_tx.send(None).unwrap();
                    return;
                };
                let renewed: Value = serde_json::from_str(&raw).unwrap();
                // Keep using this socket after the original token has expired.
                std::thread::sleep(expires.saturating_duration_since(std::time::Instant::now()));
                std::thread::sleep(Duration::from_millis(500));
                conn.send_json(&event(1, "message.delivered", 11));
                let ack = recv_json(&mut conn);
                result_tx.send(Some((renewed, ack))).unwrap();
                let _ = drain_text(&mut conn);
            }))
        }
        3 => refresh_reply(&info, "renewed-refresh", "fresh-access", "fresh-refresh"),
        _ => panic!("unexpected connection {idx}"),
    });
    let cli = Cli::new("listen-in-band-renewal");
    cli.configure_expiring(&url, None, &rfc3339_in(30));
    let child = cli.spawn(&["listen"], None);
    let (renewed, ack) = result_rx
        .recv_timeout(Duration::from_secs(15))
        .unwrap()
        .expect("listener must send auth.refresh before the access token expires");
    assert_eq!(renewed["type"], "auth.refresh");
    assert_eq!(renewed["payload"]["access_token"], "fresh-access");
    assert_eq!(ack["payload"]["cursor"], 1);
    assert_eq!(cli.state()["session"]["refresh_token"], "fresh-refresh");
    stop(child);
    server.join().unwrap();
}

/// `GET /v1/me` answering that the session is still valid (`ADR-031`).
fn me_ok(info: &RequestInfo) -> ServerAction {
    assert!(!info.is_ws_upgrade);
    assert_eq!(info.method, "GET");
    assert_eq!(info.path_and_query, "/v1/me");
    assert_eq!(info.authorization.as_deref(), Some("Bearer test-access"));
    http(
        200,
        json!({"user_id": USER, "handle": "alice", "email": "alice@example.test", "created_at": "2026-12-08T09:58:00Z"}),
    )
}

/// F1: a `4002` close whose session `GET /v1/me` still accepts is a replaced socket, not a
/// revocation: the session stays saved and the listener reconnects for the next message.
#[test]
fn listen_keeps_session_and_reconnects_when_4002_was_a_replacement() {
    let (ack_tx, ack_rx) = mpsc::channel();
    let (url, server) = start_server(4, move |idx, info| match idx {
        0 => ServerAction::Ws(Box::new(|mut conn| {
            assert_eq!(recv_json(&mut conn)["payload"]["cursor"], 0);
            conn.send_close(4002);
            let _ = conn.recv();
        })),
        1 => me_ok(&info),
        2 => {
            assert!(info.is_ws_upgrade);
            assert_eq!(info.authorization.as_deref(), Some("Bearer test-access"));
            let ack_tx = ack_tx.clone();
            ServerAction::Ws(Box::new(move |mut conn| {
                assert_eq!(recv_json(&mut conn)["payload"]["cursor"], 0);
                conn.send_json(&event(1, "message.new", 10));
                ack_tx.send(recv_json(&mut conn)).unwrap();
                assert!(drain_text(&mut conn).is_empty());
            }))
        }
        3 => http(
            200,
            json!({"messages": [message(10, PEER, "after replace", "2026-12-09T00:00:00Z")]}),
        ),
        _ => panic!("unexpected connection {idx}"),
    });
    let cli = Cli::new("listen-4002-replaced");
    cli.configure(&url, None);
    let before = cli.state();
    let mut child = cli.spawn(&["listen"], None);
    let lines = stdout_lines(&mut child);
    let out = lines_until(&lines, "  them: after replace");
    assert_eq!(
        out,
        [
            format!("event\t1\tmessage.new\t{CONVERSATION}\t#10"),
            "  them: after replace".into()
        ]
    );
    let ack = ack_rx.recv_timeout(WAIT).unwrap();
    assert_eq!(ack["type"], "sync.ack");
    assert_eq!(ack["payload"]["cursor"], 1);
    assert_eq!(cli.state()["session"], before["session"]);
    assert_eq!(cli.state()["event_cursor"], 1);
    stop(child);
    server.join().unwrap();
}

/// F1: when another long-running connection of this device keeps replacing the socket, the
/// listener stops with a clear message instead of fighting it, and keeps the session.
#[test]
fn listen_stops_with_session_kept_when_repeatedly_replaced() {
    let (url, server) = start_server(6, move |idx, info| {
        if idx % 2 == 1 {
            return me_ok(&info);
        }
        assert!(info.is_ws_upgrade);
        ServerAction::Ws(Box::new(|mut conn| {
            let _ = conn.recv();
            conn.send_close(4002);
            let _ = conn.recv();
        }))
    });
    let cli = Cli::new("listen-4002-taken-over");
    cli.configure(&url, Some(4));
    let before = cli.state();
    let output = cli.run(&["listen"], None);
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains(
            "another connection for this device took over; stop the other `relay listen` or use a separate login"
        ),
        "{stderr}"
    );
    assert!(!stderr.contains("revoked"), "{stderr}");
    assert_eq!(cli.state(), before);
    server.join().unwrap();
}

/// F1 end to end: like the server's connection registry, the fake server keeps one socket
/// per device and closes the older one with `4002` when `relay send` connects from the same
/// login. The send succeeds, and the listener keeps its session, reconnects and shows the
/// message it missed.
#[test]
fn send_while_listening_on_the_same_login_keeps_the_listener_session() {
    let current: Arc<Mutex<Option<WsConn>>> = Arc::new(Mutex::new(None));
    let accepted = Arc::new(Mutex::new(false));
    let (url, server) = start_server(5, move |_idx, info| {
        if !info.is_ws_upgrade {
            if info.path_and_query == "/v1/me" {
                return me_ok(&info);
            }
            assert!(info.path_and_query.starts_with("/v1/conversations/"));
            return http(
                200,
                json!({"messages": [message(10, USER, "raced", "2026-12-09T00:00:00Z")]}),
            );
        }
        assert_eq!(info.authorization.as_deref(), Some("Bearer test-access"));
        let current = Arc::clone(&current);
        let accepted = Arc::clone(&accepted);
        ServerAction::Ws(Box::new(move |mut conn| {
            // registry.rs: a new socket for the same (user, device) replaces the old one.
            if let Some(mut previous) = current.lock().unwrap().replace(conn.try_clone()) {
                previous.try_send_close(4002);
            }
            let first = recv_json(&mut conn);
            match first["type"].as_str() {
                Some("sync.hello") => {
                    let head = if *accepted.lock().unwrap() {
                        if first["payload"]["cursor"] == 0 {
                            conn.send_json(&event(1, "message.new", 10));
                        }
                        1
                    } else {
                        0
                    };
                    conn.send_json(
                        &json!({"version": 1, "type": "sync.caught_up", "payload": {"head": head}}),
                    );
                    let _ = drain_text(&mut conn);
                }
                Some("message.send") => {
                    *accepted.lock().unwrap() = true;
                    conn.send_json(&json!({
                        "version": 1, "type": "message.accepted",
                        "request_id": first["request_id"],
                        "payload": {
                            "message_id": MESSAGE, "conversation_id": CONVERSATION,
                            "sequence_number": 10, "created_at": "2026-12-09T00:00:00Z"
                        }
                    }));
                    let _ = conn.recv();
                }
                other => panic!("unexpected first frame {other:?}"),
            }
        }))
    });
    let cli = Cli::new("listen-send-race");
    cli.configure(&url, None);
    let before = cli.state();
    let mut child = cli.spawn(&["listen"], None);
    let lines = stdout_lines(&mut child);
    assert_eq!(lines_until(&lines, "caught up at 0"), ["caught up at 0"]);

    let sent = cli.ok(&["send", CONVERSATION, "raced"], None);
    assert_eq!(sent, format!("sent\t#10\t{MESSAGE}\n"));

    let out = lines_until(&lines, "caught up at 1");
    assert_eq!(
        out,
        [
            format!("event\t1\tmessage.new\t{CONVERSATION}\t#10"),
            "  me: raced".into(),
            "caught up at 1".into()
        ]
    );
    assert_eq!(cli.state()["session"], before["session"]);
    assert_eq!(cli.state()["event_cursor"], 1);
    stop(child);
    server.join().unwrap();
}
