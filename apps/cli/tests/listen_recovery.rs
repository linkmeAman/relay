#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

//! `relay listen` recovery paths: history retries (E3), snapshot reset (E1, `ADR-029`),
//! cross-process session updates (E2) and in-band renewal (E4, `ADR-017`).

#[path = "support/cli.rs"]
mod cli_support;
#[path = "support/ws.rs"]
mod ws_support;

use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
        mpsc,
    },
    time::Duration,
};

use cli_support::{
    CONVERSATION, Cli, DEVICE, KillOnDrop, MESSAGE, SESSION, StdoutLines, USER, rfc3339_in,
    send_sigint, stdout_lines,
};
use serde_json::{Value, json};
use ws_support::{RequestInfo, ServerAction, WsConn, WsMsg, start_server, start_stoppable_server};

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
fn lines_until(lines: &StdoutLines, last: &str) -> Vec<String> {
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
fn stop(child: KillOnDrop) {
    send_sigint(&child);
    let output = child.wait_with_output_timeout(WAIT);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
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

/// `ADR-056` item 5: the third reset without event progress stops `listen` with the
/// reset-loop error and exit status 1. The count is not saved, so each new run gets two
/// attempts again; only then does a reset without a head ask for a server upgrade.
#[test]
fn listen_reset_loop_exits_one_and_every_run_gets_two_attempts() {
    let lists = Arc::new(AtomicUsize::new(0));
    let seen = Arc::clone(&lists);
    let (url, server) = start_stoppable_server(20, move |idx, info| {
        if !info.is_ws_upgrade {
            assert!(info.path_and_query.starts_with("/v1/conversations"));
            seen.fetch_add(1, Ordering::SeqCst);
            return http(200, json!({"conversations": []}));
        }
        // Two runs of socket, list, socket, list, socket; then one socket without a head.
        let payload = if idx < 10 {
            json!({"head": 50 + idx})
        } else {
            json!({})
        };
        ServerAction::Ws(Box::new(move |mut conn| {
            let _ = recv_json(&mut conn);
            conn.send_json(&json!({
                "version": 1, "type": "sync.reset_required", "payload": payload
            }));
            assert!(drain_text(&mut conn).is_empty());
        }))
    });
    let cli = Cli::new("listen-reset-loop");
    cli.configure(&url, Some(5));
    for (attempts, cursor) in [(2, 52), (4, 57)] {
        let output = cli.run(&["listen"], None);
        assert_eq!(output.status.code(), Some(1));
        assert!(
            String::from_utf8_lossy(&output.stderr)
                .contains("repeatedly requested a history reset")
        );
        assert_eq!(lists.load(Ordering::SeqCst), attempts);
        assert_eq!(cli.state()["event_cursor"], cursor);
        assert_eq!(cli.state()["session"]["refresh_token"], "test-refresh");
    }
    let output = cli.run(&["listen"], None);
    assert!(String::from_utf8_lossy(&output.stderr).contains("upgrade the server"));
    assert_eq!(lists.load(Ordering::SeqCst), 4);
    assert_eq!(cli.state()["event_cursor"], 57);
    server.shutdown();
}

/// `PRO-037`: an event after a gap and a repeated event are neither printed nor
/// acknowledged, their body is not fetched, and `listen` resyncs from its cursor.
#[test]
fn listen_discards_gap_and_duplicate_events_and_resyncs() {
    let (url, server) = start_server(3, |idx, info| {
        assert!(info.is_ws_upgrade, "unexpected {}", info.path_and_query);
        ServerAction::Ws(Box::new(move |mut conn| {
            assert_eq!(recv_json(&mut conn)["payload"]["cursor"], 5);
            match idx {
                0 => conn.send_json(&event(7, "message.new", 11)),
                1 => conn.send_json(&event(5, "message.new", 9)),
                _ => {
                    conn.send_json(&event(6, "message.delivered", 10));
                    assert_eq!(recv_json(&mut conn)["payload"]["cursor"], 6);
                    conn.send_json(&json!({
                        "version": 1, "type": "sync.caught_up", "payload": {"head": 6}
                    }));
                }
            }
            assert!(drain_text(&mut conn).is_empty());
        }))
    });
    let cli = Cli::new("listen-event-gap");
    cli.configure(&url, Some(5));
    let mut child = cli.spawn(&["listen"], None);
    let lines = stdout_lines(&mut child);
    assert_eq!(
        lines_until(&lines, "caught up at 6"),
        [
            format!("event\t6\tmessage.delivered\t{CONVERSATION}\t#10"),
            "caught up at 6".into()
        ]
    );
    assert_eq!(cli.state()["event_cursor"], 6);
    stop(child);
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
    let (url, server) = start_server(3, move |idx, info| match idx {
        // Startup refresh: the server only issues four-second access tokens.
        0 => short_lived(&info, "test-refresh", "renewed-access", "renewed-refresh"),
        1 => {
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
        2 => refresh_reply(&info, "renewed-refresh", "fresh-access", "fresh-refresh"),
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

/// F1, conforming fix (`CE-043`, `PRO-020`): the server keeps one socket per device and
/// closes the older one with `4002`, which signs the client out. So while `relay listen`
/// runs, `relay send` (and a second `relay listen`) on the same config directory refuse
/// before opening a socket, and the listener's session and socket stay intact. A listener
/// that crashes leaves no stale lock: `send` works again right after it dies.
#[test]
fn send_refuses_while_listen_runs_and_works_after_the_listener_dies() {
    let upgrades = Arc::new(Mutex::new(0usize));
    let seen = Arc::clone(&upgrades);
    let (url, server) = start_server(2, move |idx, info| {
        assert!(
            info.is_ws_upgrade,
            "unexpected HTTP request {}",
            info.path_and_query
        );
        *seen.lock().unwrap() += 1;
        match idx {
            0 => ServerAction::Ws(Box::new(|mut conn| {
                assert_eq!(recv_json(&mut conn)["type"], "sync.hello");
                conn.send_json(
                    &json!({"version": 1, "type": "sync.caught_up", "payload": {"head": 0}}),
                );
                let _ = drain_text(&mut conn);
            })),
            1 => ServerAction::Ws(Box::new(|mut conn| {
                let frame = recv_json(&mut conn);
                assert_eq!(frame["type"], "message.send");
                conn.send_json(&json!({
                    "version": 1, "type": "message.accepted",
                    "request_id": frame["request_id"],
                    "payload": {
                        "message_id": MESSAGE, "conversation_id": CONVERSATION,
                        "sequence_number": 10, "created_at": "2026-12-09T00:00:00Z"
                    }
                }));
                let _ = conn.recv();
            })),
            _ => panic!("unexpected connection {idx}"),
        }
    });
    let cli = Cli::new("send-while-listening");
    cli.configure(&url, None);
    let before = cli.state();
    let mut listener = cli.spawn(&["listen"], None);
    let lines = stdout_lines(&mut listener);
    assert_eq!(lines_until(&lines, "caught up at 0"), ["caught up at 0"]);

    let refused = cli.run(&["send", CONVERSATION, "hello"], None);
    assert!(!refused.status.success());
    let stderr = String::from_utf8_lossy(&refused.stderr);
    assert!(stderr.contains("nothing was sent"), "{stderr}");
    assert!(stderr.contains("RELAY_CONFIG_DIR"), "{stderr}");
    assert!(refused.stdout.is_empty());

    let read = cli.run(&["read", CONVERSATION, "1"], None);
    assert!(!read.status.success());
    assert!(String::from_utf8_lossy(&read.stderr).contains("nothing was sent"));
    assert!(read.stdout.is_empty());

    let second = cli.run(&["listen"], None);
    assert!(!second.status.success());
    let stderr = String::from_utf8_lossy(&second.stderr);
    assert!(stderr.contains("another relay listen or send"), "{stderr}");

    assert_eq!(
        *upgrades.lock().unwrap(),
        1,
        "a refused command opened a socket"
    );
    assert_eq!(cli.state(), before);
    assert!(
        lines.try_recv().is_err(),
        "the listener printed more output"
    );

    // A crash (SIGKILL) releases the OS lock with the process.
    listener.kill().unwrap();
    listener.wait().unwrap();
    drop(listener);
    let sent = cli.ok(&["send", CONVERSATION, "hello"], None);
    assert_eq!(sent, format!("sent\t#10\t{MESSAGE}\n"));
    assert_eq!(cli.state()["session"], before["session"]);
    server.join().unwrap();
}

#[test]
fn listen_reset_suppresses_duplicate_snapshot_message_but_displays_omitted_and_acks_all() {
    let head = 1500u64;
    let omitted_msg = "019b0000-0000-7000-8000-000000000299";
    let (acks_tx, acks_rx) = mpsc::channel();
    let (url, server) = start_server(5, move |idx, info| match idx {
        0 => ServerAction::Ws(Box::new(move |mut conn| {
            assert_eq!(recv_json(&mut conn)["payload"]["cursor"], 5);
            conn.send_json(&json!({
                "version": 1, "type": "sync.reset_required", "payload": {"head": head}
            }));
            let _ = drain_text(&mut conn);
        })),
        1 => {
            assert!(!info.is_ws_upgrade);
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
                    message(42, USER, "in snapshot", "2026-12-09T00:01:00Z"),
                ]}),
            )
        }
        3 => {
            assert!(info.is_ws_upgrade);
            let acks_tx = acks_tx.clone();
            ServerAction::Ws(Box::new(move |mut conn| {
                assert_eq!(recv_json(&mut conn)["payload"]["cursor"], head);
                // Event 1501: post-head message that already appeared in the snapshot.
                conn.send_json(&event(head + 1, "message.new", 42));
                let ack1 = recv_json(&mut conn);
                acks_tx
                    .send(ack1["payload"]["cursor"].as_u64().unwrap())
                    .unwrap();
                // Event 1502: post-head message omitted from the snapshot.
                conn.send_json(&json!({
                    "version": 1, "type": "event", "payload": {
                        "event_seq": head + 2, "event_type": "message.new",
                        "conversation_id": CONVERSATION, "message_id": omitted_msg,
                        "sequence_number": 43
                    }
                }));
                let ack2 = recv_json(&mut conn);
                acks_tx
                    .send(ack2["payload"]["cursor"].as_u64().unwrap())
                    .unwrap();
                conn.send_json(&json!({
                    "version": 1, "type": "sync.caught_up", "payload": {"head": head + 2}
                }));
                let _ = drain_text(&mut conn);
            }))
        }
        4 => {
            assert_eq!(
                info.path_and_query,
                format!("/v1/conversations/{CONVERSATION}/messages?before=44&limit=1")
            );
            http(
                200,
                json!({"messages": [{
                    "id": omitted_msg, "sequence_number": 43, "sender_id": PEER,
                    "sender_device_id": DEVICE, "client_message_id": SESSION,
                    "content_type": "text/plain", "body": "after snapshot",
                    "created_at": "2026-12-09T00:02:00Z", "parked": false
                }]}),
            )
        }
        _ => panic!("unexpected connection {idx}"),
    });
    let cli = Cli::new("listen-reset-dedup");
    cli.configure(&url, Some(5));
    let mut child = cli.spawn(&["listen"], None);
    let lines = stdout_lines(&mut child);
    let caught_up = format!("caught up at {}", head + 2);
    let out = lines_until(&lines, &caught_up);
    assert_eq!(
        out,
        [
            format!("History reset required: showing a snapshot up to event {head}."),
            format!("chat\t{CONVERSATION}\tbob\t42"),
            "  #42\t2026-12-09T00:01:00Z\tme\tin snapshot".into(),
            format!("snapshot applied; resuming from event {head}"),
            format!("event\t{}\tmessage.new\t{CONVERSATION}\t#43", head + 2),
            "  them: after snapshot".into(),
            caught_up,
        ]
    );
    assert_eq!(acks_rx.recv_timeout(WAIT).unwrap(), head + 1);
    assert_eq!(acks_rx.recv_timeout(WAIT).unwrap(), head + 2);
    assert_eq!(cli.state()["event_cursor"], head + 2);
    stop(child);
    server.join().unwrap();
}

#[test]
fn harness_fails_on_secret_sentinel_in_streamed_stdout() {
    let mut child = KillOnDrop::new(
        std::process::Command::new("printf")
            .arg("ok line\\ntest-access\\n")
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .unwrap(),
    );
    let lines = stdout_lines(&mut child);
    let panicked = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        while lines.recv_timeout(WAIT).is_ok() {}
    }));
    assert!(
        panicked.is_err(),
        "streamed stdout containing a secret sentinel must fail the test thread"
    );

    // Also verify wait_with_output_timeout propagates streamed-line secrets even when the test
    // stops reading before the secret line arrives.
    let mut child2 = KillOnDrop::new(
        std::process::Command::new("printf")
            .arg("first\\nrotated-refresh\\n")
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .unwrap(),
    );
    let lines2 = stdout_lines(&mut child2);
    assert_eq!(lines2.recv_timeout(WAIT).unwrap(), "first");
    let wait_panicked = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        child2.wait_with_output_timeout(WAIT);
    }));
    drop(lines2);
    assert!(
        wait_panicked.is_err(),
        "wait_with_output_timeout must fail on a secret sentinel in streamed stdout"
    );
}

#[test]
fn harness_reaps_stalled_child_on_drop_and_timeout() {
    let (hello_tx, hello_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel::<()>();
    let release_rx = Arc::new(Mutex::new(release_rx));
    let (url, server) = start_server(2, move |_idx, info| {
        assert!(info.is_ws_upgrade);
        let hello_tx = hello_tx.clone();
        let release_rx = Arc::clone(&release_rx);
        ServerAction::Ws(Box::new(move |mut conn| {
            let _ = recv_json(&mut conn);
            let _ = hello_tx.send(());
            let _ = release_rx.lock().unwrap().recv();
        }))
    });

    let cli = Cli::new("harness-reap");
    cli.configure(&url, None);

    // Synchronize on the listener's sync.hello handshake before starting the short completion
    // timeout, then verify wait_with_output_timeout panics, kills, and reaps the stalled child.
    let timeout_child = cli.spawn(&["listen"], None);
    hello_rx.recv_timeout(WAIT).unwrap();
    let timeout_pid = timeout_child.id().to_string();
    let timed_out = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        timeout_child.wait_with_output_timeout(Duration::from_millis(80));
    }));
    assert!(timed_out.is_err(), "stalled listener must time out");
    assert_reaped(&timeout_pid, "on timeout");

    // KillOnDrop kills and reaps a spawned listener when dropped without stop().
    let child = cli.spawn(&["listen"], None);
    hello_rx.recv_timeout(WAIT).unwrap();
    let pid = child.id().to_string();
    drop(child);
    assert_reaped(&pid, "on drop");

    let _ = release_tx.send(());
    let _ = release_tx.send(());
    server.join().unwrap();
}

fn assert_reaped(pid: &str, context: &str) {
    let alive = std::process::Command::new("kill")
        .args(["-0", pid])
        .stderr(std::process::Stdio::null())
        .status()
        .unwrap();
    assert!(
        !alive.success(),
        "stalled child {pid} was not reaped {context}"
    );
}

fn panic_payload_text(payload: Box<dyn std::any::Any + Send>) -> String {
    if let Some(s) = payload.downcast_ref::<String>() {
        s.clone()
    } else if let Some(s) = payload.downcast_ref::<&str>() {
        (*s).to_owned()
    } else {
        "<non-string panic payload>".to_owned()
    }
}

#[test]
fn harness_omits_raw_output_and_secrets_from_timeout_diagnostics() {
    let scratch = Cli::new("timeout-redaction");
    std::fs::create_dir_all(&scratch.dir).unwrap();

    let spawn_ready_stalled = |name: &str, script: &str, streamed: bool| {
        let fifo = scratch.dir.join(format!("{name}.fifo"));
        let mkfifo = std::process::Command::new("mkfifo")
            .arg(&fifo)
            .status()
            .unwrap();
        assert!(mkfifo.success());

        let mut child = KillOnDrop::new(
            std::process::Command::new("sh")
                .args(["-c", script, "sh"])
                .arg(&fifo)
                .stdout(std::process::Stdio::piped())
                .stderr(std::process::Stdio::piped())
                .spawn()
                .unwrap(),
        );
        let lines = streamed.then(|| stdout_lines(&mut child));

        let (ready_tx, ready_rx) = mpsc::channel();
        let fifo_reader = fifo.clone();
        let reader_thread = std::thread::spawn(move || {
            let _ = ready_tx.send(std::fs::read_to_string(&fifo_reader));
        });
        assert_eq!(ready_rx.recv_timeout(WAIT).unwrap().unwrap(), "ok");
        reader_thread.join().unwrap();

        (child, lines)
    };

    // Unstreamed stdout and stderr secret sentinels on timeout.
    let (child1, _) = spawn_ready_stalled(
        "unstreamed-secrets",
        "printf 'test-access\\nopaque-stdout-body\\n'; printf 'test-refresh\\nopaque-stderr-body\\n' >&2; printf ok > \"$1\"; exec sleep 60",
        false,
    );
    let pid1 = child1.id().to_string();
    let err1 = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        child1.wait_with_output_timeout(Duration::from_millis(50));
    }))
    .expect_err("stalled child with secret sentinels must fail on timeout");
    let msg1 = panic_payload_text(err1);
    for forbidden in [
        "test-access",
        "test-refresh",
        "opaque-stdout-body",
        "opaque-stderr-body",
    ] {
        assert!(
            !msg1.contains(forbidden),
            "timeout diagnostic leaked raw output/secret {forbidden:?}: {msg1}"
        );
    }
    assert_reaped(&pid1, "after unstreamed timeout");

    // Streamed stdout + unstreamed stderr secret sentinels on timeout.
    let (child2, lines2) = spawn_ready_stalled(
        "streamed-secrets",
        "printf 'ok line\\nrotated-access\\n'; printf 'rotated-refresh\\nopaque-stderr-body\\n' >&2; printf ok > \"$1\"; exec sleep 60",
        true,
    );
    let lines2 = lines2.unwrap();
    assert_eq!(lines2.recv_timeout(WAIT).unwrap(), "ok line");
    let pid2 = child2.id().to_string();
    let err2 = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        child2.wait_with_output_timeout(Duration::from_millis(50));
    }))
    .expect_err("stalled child with streamed/stderr secrets must fail on timeout");
    drop(lines2);
    let msg2 = panic_payload_text(err2);
    for forbidden in [
        "ok line",
        "rotated-access",
        "rotated-refresh",
        "opaque-stderr-body",
    ] {
        assert!(
            !msg2.contains(forbidden),
            "streamed timeout diagnostic leaked raw output/secret {forbidden:?}: {msg2}"
        );
    }
    assert_reaped(&pid2, "after streamed timeout");

    // Non-sentinel raw output is also omitted from timeout diagnostics.
    let (child3, _) = spawn_ready_stalled(
        "raw-output-omitted",
        "printf 'private-message-body\\n'; printf 'private-stderr-note\\n' >&2; printf ok > \"$1\"; exec sleep 60",
        false,
    );
    let pid3 = child3.id().to_string();
    let err3 = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        child3.wait_with_output_timeout(Duration::from_millis(50));
    }))
    .expect_err("stalled child with raw output must fail on timeout");
    let msg3 = panic_payload_text(err3);
    assert!(
        msg3.contains("timed out"),
        "unexpected timeout message: {msg3}"
    );
    for forbidden in ["private-message-body", "private-stderr-note"] {
        assert!(
            !msg3.contains(forbidden),
            "timeout diagnostic leaked raw output {forbidden:?}: {msg3}"
        );
    }
    assert_reaped(&pid3, "after raw-output timeout");
}

/// Finding 1 (session-change guard): if another command replaced the session before
/// `listen` handles a `4001`/refresh rejection, `listen` must leave the new session intact.
#[test]
fn listen_keeps_session_replaced_by_another_command_before_4001_refresh() {
    let (hello_tx, hello_rx) = mpsc::channel();
    let (go_tx, go_rx) = mpsc::channel::<()>();
    let go_rx = Arc::new(Mutex::new(go_rx));
    let new_user = "019b0000-0000-7000-8000-000000000019";
    let new_device = "019b0000-0000-7000-8000-000000000029";
    let new_session = "019b0000-0000-7000-8000-000000000039";

    let (url, server) = start_server(2, move |idx, info| match idx {
        0 => {
            let (hello_tx, go_rx) = (hello_tx.clone(), Arc::clone(&go_rx));
            ServerAction::Ws(Box::new(move |mut conn| {
                let _ = recv_json(&mut conn);
                hello_tx.send(()).unwrap();
                go_rx.lock().unwrap().recv().unwrap();
                conn.send_close(4001);
                let _ = conn.recv();
            }))
        }
        1 => {
            assert!(!info.is_ws_upgrade);
            assert_eq!(info.path_and_query, "/v1/auth/login");
            http(
                200,
                json!({
                    "access_token": "new-access",
                    "refresh_token": "new-refresh",
                    "user_id": new_user,
                    "device_id": new_device,
                    "session_id": new_session,
                    "access_expires_at": "2099-12-08T00:00:00Z"
                }),
            )
        }
        _ => panic!("unexpected connection {idx}: {}", info.path_and_query),
    });

    let cli = Cli::new("listen-replaced-session-before-4001");
    cli.configure(&url, Some(15));
    let child = cli.spawn(&["listen"], None);
    hello_rx.recv_timeout(WAIT).unwrap();

    cli.ok(&["login", "bob"], Some("pw\n"));
    go_tx.send(()).unwrap();

    let output = child.wait_with_output_timeout(WAIT);
    assert!(!output.status.success());
    let saved = cli.state();
    assert_eq!(saved["session"]["session_id"], new_session);
    assert_eq!(saved["session"]["refresh_token"], "new-refresh");
    server.join().unwrap();
}

/// Finding 2 (history 401): HTTP history 401s do not count as socket rejections, have their
/// own consecutive bound of 3, reset on `sync.caught_up`, and stop with `connection failed`
/// (exit 4) while keeping the saved session.
#[test]
fn listen_history_401_has_own_bound_of_three_and_resets_on_caught_up() {
    let requests = Arc::new(AtomicUsize::new(0));
    let seen = Arc::clone(&requests);
    let (url, server) = start_stoppable_server(18, move |idx, info| {
        seen.fetch_add(1, Ordering::SeqCst);
        match idx {
            // Socket 4001 #1 (first: refreshes, socket count = 0).
            0 => {
                assert!(info.is_ws_upgrade);
                assert_eq!(info.authorization.as_deref(), Some("Bearer test-access"));
                ServerAction::Ws(Box::new(|mut conn| {
                    let _ = recv_json(&mut conn);
                    conn.send_close(4001);
                    let _ = conn.recv();
                }))
            }
            1 => refresh_reply(&info, "test-refresh", "access-1", "refresh-1"),
            // History 401 #1 (HTTP count = 1, socket count still 0).
            2 => {
                assert!(info.is_ws_upgrade);
                assert_eq!(info.authorization.as_deref(), Some("Bearer access-1"));
                ServerAction::Ws(Box::new(|mut conn| {
                    let _ = recv_json(&mut conn);
                    conn.send_json(&event(1, "message.new", 10));
                    let _ = drain_text(&mut conn);
                }))
            }
            3 => http(401, json!({"code": "unauthorized", "message": "expired"})),
            4 => refresh_reply(&info, "refresh-1", "access-2", "refresh-2"),
            // History 401 #2 (HTTP count = 2, socket count still 0).
            5 => {
                assert!(info.is_ws_upgrade);
                assert_eq!(info.authorization.as_deref(), Some("Bearer access-2"));
                ServerAction::Ws(Box::new(|mut conn| {
                    let _ = recv_json(&mut conn);
                    conn.send_json(&event(1, "message.new", 10));
                    let _ = drain_text(&mut conn);
                }))
            }
            6 => http(401, json!({"code": "unauthorized", "message": "expired"})),
            7 => refresh_reply(&info, "refresh-2", "access-3", "refresh-3"),
            // Socket 4001 #2 (socket count = 1; must NOT stop here even though 2 HTTP 401s happened).
            8 => {
                assert!(info.is_ws_upgrade);
                assert_eq!(info.authorization.as_deref(), Some("Bearer access-3"));
                ServerAction::Ws(Box::new(|mut conn| {
                    let _ = recv_json(&mut conn);
                    conn.send_close(4001);
                    let _ = conn.recv();
                }))
            }
            9 => refresh_reply(&info, "refresh-3", "access-4", "refresh-4"),
            // sync.caught_up resets both counters!
            10 => {
                assert!(info.is_ws_upgrade);
                assert_eq!(info.authorization.as_deref(), Some("Bearer access-4"));
                ServerAction::Ws(Box::new(|mut conn| {
                    let _ = recv_json(&mut conn);
                    conn.send_json(&json!({
                        "version": 1, "type": "sync.caught_up", "payload": {"head": 0}
                    }));
                    conn.send_json(&event(1, "message.new", 10));
                    let _ = drain_text(&mut conn);
                }))
            }
            // Consecutive history 401 #1 after caught_up -> refresh.
            11 => http(401, json!({"code": "unauthorized", "message": "expired"})),
            12 => refresh_reply(&info, "refresh-4", "access-5", "refresh-5"),
            // Consecutive history 401 #2 -> refresh.
            13 => {
                assert!(info.is_ws_upgrade);
                assert_eq!(info.authorization.as_deref(), Some("Bearer access-5"));
                ServerAction::Ws(Box::new(|mut conn| {
                    let _ = recv_json(&mut conn);
                    conn.send_json(&event(1, "message.new", 10));
                    let _ = drain_text(&mut conn);
                }))
            }
            14 => http(401, json!({"code": "unauthorized", "message": "expired"})),
            15 => refresh_reply(&info, "refresh-5", "access-6", "refresh-6"),
            // Consecutive history 401 #3 -> stops with connection failed (exit 4), no refresh.
            16 => {
                assert!(info.is_ws_upgrade);
                assert_eq!(info.authorization.as_deref(), Some("Bearer access-6"));
                ServerAction::Ws(Box::new(|mut conn| {
                    let _ = recv_json(&mut conn);
                    conn.send_json(&event(1, "message.new", 10));
                    let _ = drain_text(&mut conn);
                }))
            }
            17 => http(401, json!({"code": "unauthorized", "message": "expired"})),
            _ => panic!("unexpected connection {idx}: {}", info.path_and_query),
        }
    });

    let cli = Cli::new("listen-history-401-bound");
    cli.configure(&url, None);
    let output = cli.run(&["listen"], None);
    assert_eq!(output.status.code(), Some(4));
    assert!(
        String::from_utf8_lossy(&output.stdout).ends_with("connection failed\n"),
        "stdout: {}",
        String::from_utf8_lossy(&output.stdout)
    );
    assert_eq!(requests.load(Ordering::SeqCst), 18);
    let saved = cli.state();
    assert_eq!(saved["session"]["access_token"], "access-6");
    assert_eq!(saved["session"]["refresh_token"], "refresh-6");
    server.shutdown();
}

/// Finding 2 (snapshot 401): HTTP snapshot 401s (from `/v1/conversations` or
/// `/v1/conversations/{id}/messages`) also have a consecutive bound of 3, reset on
/// `sync.caught_up`, and stop with `connection failed` (exit 4) keeping the session.
#[test]
fn listen_snapshot_401_has_own_bound_of_three_and_resets_on_caught_up() {
    let requests = Arc::new(AtomicUsize::new(0));
    let seen = Arc::clone(&requests);
    let (url, server) = start_stoppable_server(14, move |idx, info| {
        seen.fetch_add(1, Ordering::SeqCst);
        match idx {
            // Snapshot 401 #1 on list_conversations -> refresh.
            0 => ServerAction::Ws(Box::new(|mut conn| {
                let _ = recv_json(&mut conn);
                conn.send_json(&json!({
                    "version": 1, "type": "sync.reset_required", "payload": {"head": 50}
                }));
                let _ = drain_text(&mut conn);
            })),
            1 => http(401, json!({"code": "unauthorized", "message": "expired"})),
            2 => refresh_reply(&info, "test-refresh", "access-1", "refresh-1"),
            // Caught up resets snapshot HTTP count (not the ADR-056 attempts), then emits
            // reset_required.
            3 => {
                assert!(info.is_ws_upgrade);
                assert_eq!(info.authorization.as_deref(), Some("Bearer access-1"));
                ServerAction::Ws(Box::new(|mut conn| {
                    let _ = recv_json(&mut conn);
                    conn.send_json(&json!({
                        "version": 1, "type": "sync.caught_up", "payload": {"head": 5}
                    }));
                    conn.send_json(&json!({
                        "version": 1, "type": "sync.reset_required", "payload": {"head": 50}
                    }));
                    let _ = drain_text(&mut conn);
                }))
            }
            // Consecutive snapshot 401 #1 (list_conversations) -> refresh.
            4 => http(401, json!({"code": "unauthorized", "message": "expired"})),
            5 => refresh_reply(&info, "refresh-1", "access-2", "refresh-2"),
            // Two attempts failed, so only event progress allows more (ADR-056 item 5).
            // Consecutive snapshot 401 #2 (messages endpoint inside snapshot) -> refresh.
            6 => {
                assert!(info.is_ws_upgrade);
                assert_eq!(info.authorization.as_deref(), Some("Bearer access-2"));
                ServerAction::Ws(Box::new(|mut conn| {
                    let _ = recv_json(&mut conn);
                    conn.send_json(&event(6, "conversation.created", 0));
                    assert_eq!(recv_json(&mut conn)["payload"]["cursor"], 6);
                    conn.send_json(&json!({
                        "version": 1, "type": "sync.reset_required", "payload": {"head": 50}
                    }));
                    let _ = drain_text(&mut conn);
                }))
            }
            7 => http(
                200,
                json!({"conversations": [{
                    "id": CONVERSATION, "kind": "direct",
                    "peer": {"user_id": PEER, "handle": "bob"},
                    "last_sequence": 10, "created_at": "2026-12-08T12:00:00Z"
                }]}),
            ),
            8 => http(401, json!({"code": "unauthorized", "message": "expired"})),
            9 => refresh_reply(&info, "refresh-2", "access-3", "refresh-3"),
            // Consecutive snapshot 401 #3 -> stops at 3 with connection failed (exit 4).
            10 => {
                assert!(info.is_ws_upgrade);
                assert_eq!(info.authorization.as_deref(), Some("Bearer access-3"));
                ServerAction::Ws(Box::new(|mut conn| {
                    let _ = recv_json(&mut conn);
                    conn.send_json(&json!({
                        "version": 1, "type": "sync.reset_required", "payload": {"head": 50}
                    }));
                    let _ = drain_text(&mut conn);
                }))
            }
            11 => http(401, json!({"code": "unauthorized", "message": "expired"})),
            _ => panic!("unexpected connection {idx}: {}", info.path_and_query),
        }
    });

    let cli = Cli::new("listen-snapshot-401-bound");
    cli.configure(&url, Some(5));
    let output = cli.run(&["listen"], None);
    assert_eq!(output.status.code(), Some(4));
    assert!(
        String::from_utf8_lossy(&output.stdout).ends_with("connection failed\n"),
        "stdout: {}",
        String::from_utf8_lossy(&output.stdout)
    );
    assert_eq!(requests.load(Ordering::SeqCst), 12);
    let saved = cli.state();
    assert_eq!(saved["session"]["access_token"], "access-3");
    assert_eq!(saved["session"]["refresh_token"], "refresh-3");
    assert_eq!(saved["event_cursor"], 6);
    server.shutdown();
}

/// Finding 5 (in-band rotation): if an open socket rotated in-band and is then rejected
/// with `4001`, `listen` reconnects with that rotated token before refreshing, and the
/// rejection still counts under M5.
#[test]
fn listen_reconnects_with_in_band_rotated_token_before_refreshing_and_counts() {
    let requests = Arc::new(AtomicUsize::new(0));
    let seen = Arc::clone(&requests);
    let (url, server) = start_stoppable_server(9, move |idx, info| {
        seen.fetch_add(1, Ordering::SeqCst);
        match idx {
            // Startup (`ensure_fresh_listen_session`) issues a 4s token so in-band renewal
            // triggers promptly.
            0 => {
                assert!(!info.is_ws_upgrade);
                assert_eq!(info.path_and_query, "/v1/auth/refresh");
                assert_eq!(info.body, json!({"refresh_token": "test-refresh"}));
                http(
                    200,
                    json!({
                        "access_token": "short-access",
                        "refresh_token": "short-refresh",
                        "access_expires_at": rfc3339_in(4)
                    }),
                )
            }
            // Socket 0 connects with short-access, waits for auth.refresh("inband-access"), then sends 4001.
            1 => {
                assert!(info.is_ws_upgrade);
                assert_eq!(info.authorization.as_deref(), Some("Bearer short-access"));
                ServerAction::Ws(Box::new(|mut conn| {
                    let _ = recv_json(&mut conn);
                    let renewed = recv_json(&mut conn);
                    assert_eq!(renewed["type"], "auth.refresh");
                    assert_eq!(renewed["payload"]["access_token"], "inband-access");
                    conn.send_close(4001);
                    let _ = conn.recv();
                }))
            }
            // In-band renewal rotates short-refresh -> inband-access (short-lived too, to ensure
            // ensure_fresh_listen_session does not spend it before trying it on the next socket!).
            2 => {
                assert!(!info.is_ws_upgrade);
                assert_eq!(info.path_and_query, "/v1/auth/refresh");
                assert_eq!(info.body, json!({"refresh_token": "short-refresh"}));
                http(
                    200,
                    json!({
                        "access_token": "inband-access",
                        "refresh_token": "inband-refresh",
                        "access_expires_at": rfc3339_in(30)
                    }),
                )
            }
            // Must reconnect directly with Bearer inband-access without refreshing first!
            // That previous rejection counted as the first (refresh_requested=true, count=0);
            // this rejection is count 1 -> refresh.
            3 => {
                assert!(info.is_ws_upgrade);
                assert_eq!(info.authorization.as_deref(), Some("Bearer inband-access"));
                ServerAction::Ws(Box::new(|mut conn| {
                    let _ = recv_json(&mut conn);
                    conn.send_close(4001);
                    let _ = conn.recv();
                }))
            }
            4 => refresh_reply(&info, "inband-refresh", "access-2", "refresh-2"),
            // Count 2 -> refresh.
            5 => {
                assert!(info.is_ws_upgrade);
                assert_eq!(info.authorization.as_deref(), Some("Bearer access-2"));
                ServerAction::Ws(Box::new(|mut conn| {
                    let _ = recv_json(&mut conn);
                    conn.send_close(4001);
                    let _ = conn.recv();
                }))
            }
            6 => refresh_reply(&info, "refresh-2", "access-3", "refresh-3"),
            // Count 3 -> stops with connection failed (exit 4).
            7 => {
                assert!(info.is_ws_upgrade);
                assert_eq!(info.authorization.as_deref(), Some("Bearer access-3"));
                ServerAction::Ws(Box::new(|mut conn| {
                    let _ = recv_json(&mut conn);
                    conn.send_close(4001);
                    let _ = conn.recv();
                }))
            }
            _ => panic!("unexpected connection {idx}: {}", info.path_and_query),
        }
    });

    let cli = Cli::new("listen-inband-rotated-4001");
    cli.configure_expiring(&url, Some(15), &rfc3339_in(30));
    let output = cli.run(&["listen"], None);
    assert_eq!(output.status.code(), Some(4));
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        "connection failed\n"
    );
    assert_eq!(requests.load(Ordering::SeqCst), 8);
    assert_eq!(cli.state()["session"]["refresh_token"], "refresh-3");
    server.shutdown();
}

/// Finding 5 (external rotation): if another command rotated the session while `listen`
/// was connected, a `4001` rejection tries that rotated token before refreshing and still
/// counts as a rejection under M5.
#[test]
fn listen_reconnects_with_externally_rotated_token_before_refreshing_and_counts() {
    let (hello_tx, hello_rx) = mpsc::channel();
    let (go_tx, go_rx) = mpsc::channel::<()>();
    let go_rx = Arc::new(Mutex::new(go_rx));
    let requests = Arc::new(AtomicUsize::new(0));
    let seen = Arc::clone(&requests);

    let (url, server) = start_stoppable_server(9, move |idx, info| {
        seen.fetch_add(1, Ordering::SeqCst);
        match idx {
            0 => {
                assert!(info.is_ws_upgrade);
                assert_eq!(info.authorization.as_deref(), Some("Bearer test-access"));
                let (hello_tx, go_rx) = (hello_tx.clone(), Arc::clone(&go_rx));
                ServerAction::Ws(Box::new(move |mut conn| {
                    let _ = recv_json(&mut conn);
                    hello_tx.send(()).unwrap();
                    go_rx.lock().unwrap().recv().unwrap();
                    conn.send_close(4001);
                    let _ = conn.recv();
                }))
            }
            // External `relay refresh` rotates to a token with <60s remaining (30s).
            1 => {
                assert!(!info.is_ws_upgrade);
                assert_eq!(info.path_and_query, "/v1/auth/refresh");
                assert_eq!(info.body, json!({"refresh_token": "test-refresh"}));
                http(
                    200,
                    json!({
                        "access_token": "ext-access",
                        "refresh_token": "ext-refresh",
                        "access_expires_at": rfc3339_in(30)
                    }),
                )
            }
            // Must try Bearer ext-access before refreshing! Rejection is count 1.
            2 => {
                assert!(info.is_ws_upgrade);
                assert_eq!(info.authorization.as_deref(), Some("Bearer ext-access"));
                ServerAction::Ws(Box::new(|mut conn| {
                    let _ = recv_json(&mut conn);
                    conn.send_close(4001);
                    let _ = conn.recv();
                }))
            }
            3 => refresh_reply(&info, "ext-refresh", "access-2", "refresh-2"),
            // Count 2.
            4 => {
                assert!(info.is_ws_upgrade);
                assert_eq!(info.authorization.as_deref(), Some("Bearer access-2"));
                ServerAction::Ws(Box::new(|mut conn| {
                    let _ = recv_json(&mut conn);
                    conn.send_close(4001);
                    let _ = conn.recv();
                }))
            }
            5 => refresh_reply(&info, "refresh-2", "access-3", "refresh-3"),
            // Count 3 -> stop.
            6 => {
                assert!(info.is_ws_upgrade);
                assert_eq!(info.authorization.as_deref(), Some("Bearer access-3"));
                ServerAction::Ws(Box::new(|mut conn| {
                    let _ = recv_json(&mut conn);
                    conn.send_close(4001);
                    let _ = conn.recv();
                }))
            }
            _ => panic!("unexpected connection {idx}: {}", info.path_and_query),
        }
    });

    let cli = Cli::new("listen-external-rotated-4001");
    cli.configure(&url, Some(15));
    let child = cli.spawn(&["listen"], None);
    hello_rx.recv_timeout(WAIT).unwrap();
    assert_eq!(cli.ok(&["refresh"], None), "Session refreshed.\n");
    go_tx.send(()).unwrap();

    let output = child.wait_with_output_timeout(WAIT);
    assert_eq!(output.status.code(), Some(4));
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        "connection failed\n"
    );
    assert_eq!(requests.load(Ordering::SeqCst), 7);
    assert_eq!(cli.state()["session"]["refresh_token"], "refresh-3");
    server.shutdown();
}

#[test]
fn listen_sigint_during_refresh_retry_backoff_exits_cleanly() {
    let requests = Arc::new(AtomicUsize::new(0));
    let seen = Arc::clone(&requests);
    let (refresh_tx, refresh_rx) = mpsc::channel();
    let (url, server) = start_stoppable_server(8, move |idx, info| {
        seen.fetch_add(1, Ordering::SeqCst);
        if idx == 0 {
            assert!(info.is_ws_upgrade);
            return ServerAction::Ws(Box::new(|mut conn| {
                let _ = recv_json(&mut conn);
                conn.send_close(4001);
                let _ = conn.recv();
            }));
        }
        assert!(!info.is_ws_upgrade);
        assert_eq!(info.path_and_query, "/v1/auth/refresh");
        let _ = refresh_tx.send(idx);
        http(503, json!({"code": "internal", "message": "unavailable"}))
    });

    let cli = Cli::new("listen-sigint-refresh-backoff");
    cli.configure(&url, Some(15));
    let child = cli.spawn(&["listen"], None);

    // Wait for the first 503, then ensure a retry does not immediately fire so SIGINT
    // lands while `listen` is waiting in `sleep_reconnect` backoff.
    refresh_rx.recv_timeout(WAIT).unwrap();
    for _ in 0..4 {
        match refresh_rx.recv_timeout(Duration::from_millis(50)) {
            Ok(_) => continue,
            Err(mpsc::RecvTimeoutError::Timeout) => break,
            Err(mpsc::RecvTimeoutError::Disconnected) => panic!("server stopped unexpectedly"),
        }
    }

    send_sigint(&child);
    let output = child.wait_with_output_timeout(WAIT);
    assert!(
        output.status.success(),
        "expected clean exit, got {:?}: {}",
        output.status.code(),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(output.stdout.is_empty());
    assert!(output.stderr.is_empty());
    assert!(
        requests.load(Ordering::SeqCst) < 7,
        "listener should not exhaust all refresh retries after SIGINT"
    );
    assert_eq!(cli.state()["session"]["refresh_token"], "test-refresh");
    server.shutdown();
}

#[test]
fn listen_sigint_during_gated_refresh_saves_rotation_and_exits_cleanly() {
    let requests = Arc::new(AtomicUsize::new(0));
    let seen = Arc::clone(&requests);
    let (refresh_tx, refresh_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel::<()>();
    let release_rx = Arc::new(Mutex::new(release_rx));

    let (url, server) = start_stoppable_server(3, move |idx, info| {
        seen.fetch_add(1, Ordering::SeqCst);
        match idx {
            0 => {
                assert!(info.is_ws_upgrade);
                ServerAction::Ws(Box::new(|mut conn| {
                    let _ = recv_json(&mut conn);
                    conn.send_close(4001);
                    let _ = conn.recv();
                }))
            }
            1 => {
                assert!(!info.is_ws_upgrade);
                assert_eq!(info.path_and_query, "/v1/auth/refresh");
                refresh_tx.send(()).unwrap();
                release_rx.lock().unwrap().recv().unwrap();
                refresh_reply(&info, "test-refresh", "rotated-access", "rotated-refresh")
            }
            _ => panic!("unexpected connection {idx}: {}", info.path_and_query),
        }
    });

    let cli = Cli::new("listen-sigint-gated-refresh");
    cli.configure(&url, Some(15));
    let child = cli.spawn(&["listen"], None);

    refresh_rx.recv_timeout(WAIT).unwrap();
    send_sigint(&child);
    release_tx.send(()).unwrap();

    let output = child.wait_with_output_timeout(WAIT);
    assert!(
        output.status.success(),
        "expected clean exit, got {:?}: {}",
        output.status.code(),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(output.stdout.is_empty());
    assert!(output.stderr.is_empty());
    assert_eq!(requests.load(Ordering::SeqCst), 2);
    let saved = cli.state();
    assert_eq!(saved["session"]["access_token"], "rotated-access");
    assert_eq!(saved["session"]["refresh_token"], "rotated-refresh");
    server.shutdown();
}

#[test]
fn listen_sigint_during_gated_startup_refresh_saves_rotation_and_exits_cleanly() {
    let requests = Arc::new(AtomicUsize::new(0));
    let seen = Arc::clone(&requests);
    let (refresh_tx, refresh_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel::<()>();
    let release_rx = Arc::new(Mutex::new(release_rx));

    let (url, server) = start_stoppable_server(2, move |idx, info| {
        seen.fetch_add(1, Ordering::SeqCst);
        match idx {
            // Gate the very first refresh of `listen` (`ensure_fresh_listen_session`), after
            // `Shutdown` is already registered.
            0 => {
                assert!(!info.is_ws_upgrade);
                assert_eq!(info.path_and_query, "/v1/auth/refresh");
                refresh_tx.send(()).unwrap();
                release_rx.lock().unwrap().recv().unwrap();
                refresh_reply(&info, "test-refresh", "rotated-access", "rotated-refresh")
            }
            _ => panic!("unexpected connection {idx}: {}", info.path_and_query),
        }
    });

    let cli = Cli::new("listen-sigint-gated-startup-refresh");
    cli.configure_expiring(&url, Some(15), &rfc3339_in(30));
    let child = cli.spawn(&["listen"], None);

    refresh_rx.recv_timeout(WAIT).unwrap();
    send_sigint(&child);
    release_tx.send(()).unwrap();

    let output = child.wait_with_output_timeout(WAIT);
    assert!(
        output.status.success(),
        "expected clean exit, got {:?}: {}",
        output.status.code(),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(output.stdout.is_empty());
    assert!(output.stderr.is_empty());
    assert_eq!(requests.load(Ordering::SeqCst), 1);
    let saved = cli.state();
    assert_eq!(saved["session"]["access_token"], "rotated-access");
    assert_eq!(saved["session"]["refresh_token"], "rotated-refresh");
    server.shutdown();
}

#[test]
fn harness_fails_on_invalid_utf8_text_frame_without_printing_content() {
    let payload = [0xff, 0xfe, b's', b'e', b'c', b'r', b'e', b't'];
    let mut bytes = Vec::new();
    ws_support::write_frame(&mut bytes, 0x81, &payload).unwrap();
    let mut cursor = std::io::Cursor::new(bytes);

    let err = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        ws_support::read_frame(&mut cursor, true)
    }))
    .map(|_| ())
    .expect_err("invalid UTF-8 text frame must fail the test");
    let msg = panic_payload_text(err);
    assert!(msg.contains("UTF-8"), "unexpected panic message: {msg}");
    assert!(
        !msg.contains("secret") && !msg.contains("255") && !msg.contains("254"),
        "panic message leaked frame content: {msg}"
    );
}
