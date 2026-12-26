#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

#[path = "support/cli.rs"]
mod cli_support;
#[path = "support/ws.rs"]
mod ws_support;

use std::{
    fs,
    io::{BufRead, BufReader},
    net::TcpListener,
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
        mpsc,
    },
    thread,
    time::Duration,
};

use cli_support::{
    CONVERSATION, Cli, DEVICE, MESSAGE, SESSION, USER, assert_no_secrets, send_sigint, stdout_lines,
};
use serde_json::{Value, json};
use ws_support::{ServerAction, WsMsg, start_server, start_stoppable_server};

#[test]
fn send_prints_accepted_sequence_and_message_id() {
    let (url, thread) = start_server(1, |_idx, info| {
        assert!(info.is_ws_upgrade);
        assert_eq!(info.path_and_query, "/v1/ws");
        assert!(!info.path_and_query.contains("token"));
        assert_eq!(info.authorization.as_deref(), Some("Bearer test-access"));
        ServerAction::Ws(Box::new(|mut conn| {
            let Some(WsMsg::Text(raw)) = conn.recv() else {
                panic!("expected message.send");
            };
            let frame: Value = serde_json::from_str(&raw).unwrap();
            assert_eq!(frame["type"], "message.send");
            assert_eq!(frame["payload"]["conversation_id"], CONVERSATION);
            assert_eq!(frame["payload"]["content_type"], "text/plain");
            assert_eq!(frame["payload"]["body"], "hello world");
            assert!(frame["payload"]["client_message_id"].is_string());
            let req_id = frame["request_id"].as_str().unwrap();
            conn.send_json(&json!({
                "version": 1,
                "type": "message.accepted",
                "request_id": req_id,
                "payload": {
                    "message_id": MESSAGE,
                    "conversation_id": CONVERSATION,
                    "sequence_number": 42,
                    "created_at": "2026-12-09T00:00:00Z"
                }
            }));
            let _ = conn.recv();
        }))
    });

    let cli = Cli::new("send-ok");
    cli.configure(&url, None);
    let out = cli.ok(&["send", CONVERSATION, "hello", "world"], None);
    assert_eq!(out, format!("sent\t#42\t{MESSAGE}\n"));
    thread.join().unwrap();
}

#[test]
fn send_reads_one_line_from_stdin_when_text_is_dash() {
    let (url, thread) = start_server(1, |_idx, info| {
        assert!(info.is_ws_upgrade);
        ServerAction::Ws(Box::new(|mut conn| {
            let Some(WsMsg::Text(raw)) = conn.recv() else {
                panic!("expected message.send");
            };
            let frame: Value = serde_json::from_str(&raw).unwrap();
            assert_eq!(frame["payload"]["body"], "from stdin");
            conn.send_json(&json!({
                "version": 1,
                "type": "message.accepted",
                "request_id": frame["request_id"],
                "payload": {
                    "message_id": MESSAGE,
                    "conversation_id": CONVERSATION,
                    "sequence_number": 7,
                    "created_at": "2026-12-09T00:00:00Z"
                }
            }));
            let _ = conn.recv();
        }))
    });

    let cli = Cli::new("send-stdin");
    cli.configure(&url, None);
    let out = cli.ok(
        &["send", CONVERSATION, "-"],
        Some("from stdin\r\nsecond line ignored\n"),
    );
    assert_eq!(out, format!("sent\t#7\t{MESSAGE}\n"));
    thread.join().unwrap();
}

#[test]
fn send_error_frame_forbidden_exits_nonzero_with_friendly_message() {
    let (url, thread) = start_server(1, |_idx, info| {
        assert!(info.is_ws_upgrade);
        ServerAction::Ws(Box::new(|mut conn| {
            let Some(WsMsg::Text(raw)) = conn.recv() else {
                panic!("expected message.send");
            };
            let frame: Value = serde_json::from_str(&raw).unwrap();
            conn.send_json(&json!({
                "version": 1,
                "type": "error",
                "request_id": frame["request_id"],
                "payload": {
                    "code": "forbidden",
                    "message": "secret-server-message",
                    "retryable": false
                }
            }));
            let _ = conn.recv();
        }))
    });

    let cli = Cli::new("send-forbidden");
    cli.configure(&url, None);
    let output = cli.run(&["send", CONVERSATION, "hi"], None);
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stdout).is_empty());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("Not sent."));
    assert!(!stderr.contains("You are not in that chat."));
    assert!(!stderr.contains("secret-server-message"));
    thread.join().unwrap();
}

#[test]
fn read_error_frame_forbidden_exits_nonzero_with_not_in_chat_message() {
    let (listed_tx, listed_rx) = mpsc::channel();
    let listed_rx = Arc::new(Mutex::new(listed_rx));
    let (url, server) = start_stoppable_server(2, move |_idx, info| {
        if !info.is_ws_upgrade {
            let _ = listed_tx.send(());
            return ServerAction::Http {
                status: 200,
                body: json!({ "conversations": [] }).to_string(),
            };
        }
        let listed_rx = Arc::clone(&listed_rx);
        ServerAction::Ws(Box::new(move |mut conn| {
            let Some(WsMsg::Text(_)) = conn.recv() else {
                panic!("expected sync.hello");
            };
            conn.send_json(&json!({
                "version": 1,
                "type": "sync.caught_up",
                "payload": { "head": 0 }
            }));
            let Some(WsMsg::Text(raw)) = conn.recv() else {
                panic!("expected conversation.read");
            };
            let frame: Value = serde_json::from_str(&raw).unwrap();
            assert_eq!(frame["type"], "conversation.read");
            listed_rx
                .lock()
                .unwrap()
                .recv_timeout(Duration::from_secs(10))
                .unwrap();
            conn.send_json(&json!({
                "version": 1,
                "type": "error",
                "request_id": frame["request_id"],
                "payload": {
                    "code": "forbidden",
                    "message": "secret-server-message",
                    "retryable": false
                }
            }));
            let _ = conn.recv();
        }))
    });

    let cli = Cli::new("read-forbidden");
    cli.configure(&url, None);
    let output = cli.run(&["read", CONVERSATION, "5"], None);
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stdout).is_empty());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("You are not in that chat."), "{stderr}");
    assert!(!stderr.contains("Not sent."), "{stderr}");
    assert!(!stderr.contains("secret-server-message"), "{stderr}");
    server.shutdown();
}

#[test]
fn send_empty_or_whitespace_body_fails_with_zero_connections() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());

    let cli = Cli::new("send-empty");
    cli.configure(&url, None);

    for (args, stdin_text) in [
        (&["send", CONVERSATION, ""][..], None),
        (&["send", CONVERSATION, "   ", "\t"][..], None),
        (&["send", CONVERSATION, "-"][..], Some("   \n")),
        (&["send", CONVERSATION, "-"][..], Some("")),
    ] {
        let output = cli.run(args, stdin_text);
        assert!(!output.status.success());
        assert!(String::from_utf8_lossy(&output.stdout).is_empty());
        assert!(String::from_utf8_lossy(&output.stderr).contains("message body cannot be empty"));
        assert!(
            matches!(
                listener.accept(),
                Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock
            ),
            "empty body must not open any connection"
        );
    }
}

#[test]
fn listen_streams_backlog_caught_up_and_live_event_with_ack_and_persisted_cursor() {
    let (ack_tx, ack_rx) = mpsc::channel();
    let (url, thread) = start_server(3, move |idx, info| {
        if idx > 0 {
            let (seq, sender_id, body_text) = match idx {
                1 => (10, USER, "backlog message"),
                2 => (12, "019b0000-0000-7000-8000-000000000011", "live message"),
                _ => panic!("unexpected connection {idx}"),
            };
            assert!(!info.is_ws_upgrade);
            assert_eq!(info.method, "GET");
            assert_eq!(
                info.path_and_query,
                format!(
                    "/v1/conversations/{CONVERSATION}/messages?before={}&limit=1",
                    seq + 1
                )
            );
            assert_eq!(info.authorization.as_deref(), Some("Bearer test-access"));
            return ServerAction::Http {
                status: 200,
                body: json!({
                    "messages": [{
                        "id": MESSAGE,
                        "sequence_number": seq,
                        "sender_id": sender_id,
                        "sender_device_id": DEVICE,
                        "client_message_id": SESSION,
                        "content_type": "text/plain",
                        "body": body_text,
                        "created_at": "2026-12-09T00:00:00Z",
                        "parked": false
                    }]
                })
                .to_string(),
            };
        }
        assert!(info.is_ws_upgrade);
        assert_eq!(info.authorization.as_deref(), Some("Bearer test-access"));
        let ack_tx = ack_tx.clone();
        ServerAction::Ws(Box::new(move |mut conn| {
            let Some(WsMsg::Text(hello_raw)) = conn.recv() else {
                panic!("expected sync.hello");
            };
            let hello: Value = serde_json::from_str(&hello_raw).unwrap();
            assert_eq!(hello["type"], "sync.hello");
            assert_eq!(hello["payload"]["cursor"], 0);

            conn.send_json(&json!({
                "version": 1,
                "type": "event",
                "payload": {
                    "event_seq": 1,
                    "event_type": "message.new",
                    "conversation_id": CONVERSATION,
                    "message_id": MESSAGE,
                    "sequence_number": 10
                }
            }));
            let Some(WsMsg::Text(ack1)) = conn.recv() else {
                panic!("expected ack 1");
            };
            let ack1: Value = serde_json::from_str(&ack1).unwrap();
            assert_eq!(ack1["type"], "sync.ack");
            assert_eq!(ack1["payload"]["cursor"], 1);

            conn.send_json(&json!({
                "version": 1,
                "type": "event",
                "payload": {
                    "event_seq": 2,
                    "event_type": "message.delivered",
                    "conversation_id": CONVERSATION,
                    "message_id": MESSAGE,
                    "sequence_number": 11
                }
            }));
            let Some(WsMsg::Text(ack2)) = conn.recv() else {
                panic!("expected ack 2");
            };
            let ack2: Value = serde_json::from_str(&ack2).unwrap();
            assert_eq!(ack2["payload"]["cursor"], 2);

            conn.send_json(&json!({
                "version": 1,
                "type": "sync.caught_up",
                "payload": { "head": 2 }
            }));

            conn.send_json(&json!({
                "version": 1,
                "type": "event",
                "payload": {
                    "event_seq": 3,
                    "event_type": "message.new",
                    "conversation_id": CONVERSATION,
                    "message_id": MESSAGE,
                    "sequence_number": 12
                }
            }));
            let Some(WsMsg::Text(ack3)) = conn.recv() else {
                panic!("expected ack 3");
            };
            let ack3: Value = serde_json::from_str(&ack3).unwrap();
            assert_eq!(ack3["payload"]["cursor"], 3);
            ack_tx.send(()).unwrap();
            let _ = conn.recv();
        }))
    });

    let cli = Cli::new("listen-stream");
    cli.configure(&url, None);
    let child = cli.spawn(&["listen"], None);
    ack_rx.recv_timeout(Duration::from_secs(5)).unwrap();
    send_sigint(&child);
    let output = child.wait_with_output_timeout(Duration::from_secs(10));
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        String::from_utf8(output.stdout).unwrap(),
        format!(
            "event\t1\tmessage.new\t{CONVERSATION}\t#10\n  \
             me: backlog message\n\
             event\t2\tmessage.delivered\t{CONVERSATION}\t#11\n\
             caught up at 2\n\
             event\t3\tmessage.new\t{CONVERSATION}\t#12\n  \
             them: live message\n"
        )
    );
    assert_eq!(cli.state()["event_cursor"], 3);
    thread.join().unwrap();

    // Second listen without cursor resumes from persisted cursor 3.
    let (url2, thread2) = start_server(1, |_idx, info| {
        assert!(info.is_ws_upgrade);
        ServerAction::Ws(Box::new(|mut conn| {
            let Some(WsMsg::Text(hello_raw)) = conn.recv() else {
                panic!("expected sync.hello");
            };
            let hello: Value = serde_json::from_str(&hello_raw).unwrap();
            assert_eq!(hello["payload"]["cursor"], 3);
            conn.send_json(&json!({
                "version": 1,
                "type": "sync.caught_up",
                "payload": { "head": 3 }
            }));
            let _ = conn.recv();
        }))
    });
    // Rewrite server_url only in session.json to keep saved event_cursor = 3.
    let mut state = cli.state();
    state["server_url"] = json!(url2);
    fs::write(cli.dir.join("session.json"), state.to_string()).unwrap();

    let mut child2 = cli.spawn(&["listen"], None);
    let lines2 = stdout_lines(&mut child2);
    let line = lines2.recv_timeout(Duration::from_secs(5)).unwrap();
    assert_eq!(line, "caught up at 3");
    send_sigint(&child2);
    let output2 = child2.wait_with_output_timeout(Duration::from_secs(10));
    assert!(output2.status.success());
    thread2.join().unwrap();
}

#[test]
fn listen_clears_session_on_4002_and_exits_nonzero() {
    let (url, thread) = start_server(1, |_idx, info| {
        assert!(info.is_ws_upgrade);
        ServerAction::Ws(Box::new(|mut conn| {
            let _ = conn.recv();
            conn.send_close(4002);
            let _ = conn.recv();
        }))
    });

    let cli = Cli::new("listen-4002");
    cli.configure(&url, Some(15));
    let output = cli.run(&["listen"], None);
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("revoked"));
    assert!(cli.state()["session"].is_null());
    assert!(cli.state()["event_cursor"].is_null());
    thread.join().unwrap();
}

/// ADR-040 (`CE-043`, `PRO-020`): a controlled peer closes with `4012` (the real server
/// does not send it yet). `listen` prints "replaced" and exits with status 3, keeps the
/// saved session and cursor, and makes no second connection or refresh. A later
/// `listen` reconnects with the same saved session and cursor.
#[test]
fn listen_stops_on_4012_keeps_session_and_does_not_reconnect() {
    let requests = Arc::new(AtomicUsize::new(0));
    let seen = Arc::clone(&requests);
    // A second step only counts a reconnect; the server thread is not joined.
    let (url, _server) = start_server(2, move |idx, info| {
        seen.fetch_add(1, Ordering::SeqCst);
        assert_eq!(idx, 0, "unexpected request {}", info.path_and_query);
        assert!(info.is_ws_upgrade);
        ServerAction::Ws(Box::new(|mut conn| {
            let _ = conn.recv();
            conn.send_close(4012);
            let _ = conn.recv();
        }))
    });

    let cli = Cli::new("listen-4012");
    cli.configure(&url, Some(15));
    let before = cli.state();
    let output = cli.run(&["listen"], None);
    assert_eq!(output.status.code(), Some(3));
    assert_eq!(String::from_utf8_lossy(&output.stdout), "replaced\n");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.starts_with("replaced: "), "{stderr}");
    assert!(!stderr.contains("revoked"), "{stderr}");
    assert_no_secrets(&output.stdout, &output.stderr);
    thread::sleep(Duration::from_millis(300));
    assert_eq!(
        requests.load(Ordering::SeqCst),
        1,
        "no reconnect or refresh"
    );
    assert_eq!(cli.state(), before);

    // A later invocation is the explicit reconnect: same session, same cursor.
    let (url2, server2) = start_server(1, |_idx, info| {
        assert!(info.is_ws_upgrade);
        assert_eq!(info.authorization.as_deref(), Some("Bearer test-access"));
        ServerAction::Ws(Box::new(|mut conn| {
            let Some(WsMsg::Text(hello)) = conn.recv() else {
                panic!("expected sync.hello");
            };
            let hello: Value = serde_json::from_str(&hello).unwrap();
            assert_eq!(hello["payload"]["cursor"], 15);
            conn.send_json(&json!({
                "version": 1, "type": "sync.caught_up", "payload": { "head": 15 }
            }));
            let _ = conn.recv();
        }))
    });
    let mut state = cli.state();
    state["server_url"] = json!(url2);
    fs::write(cli.dir.join("session.json"), state.to_string()).unwrap();
    let mut child = cli.spawn(&["listen"], None);
    let lines = stdout_lines(&mut child);
    assert_eq!(
        lines.recv_timeout(Duration::from_secs(5)).unwrap(),
        "caught up at 15"
    );
    send_sigint(&child);
    assert!(
        child
            .wait_with_output_timeout(Duration::from_secs(10))
            .status
            .success()
    );
    server2.join().unwrap();
}

#[test]
fn listen_refreshes_once_on_4001_and_reconnects() {
    let (url, thread) = start_server(3, |idx, info| match idx {
        0 => {
            assert!(info.is_ws_upgrade);
            assert_eq!(info.authorization.as_deref(), Some("Bearer test-access"));
            ServerAction::Ws(Box::new(|mut conn| {
                let _ = conn.recv();
                conn.send_close(4001);
                let _ = conn.recv();
            }))
        }
        1 => {
            assert!(!info.is_ws_upgrade);
            assert_eq!(info.method, "POST");
            assert_eq!(info.path_and_query, "/v1/auth/refresh");
            assert_eq!(info.body, json!({"refresh_token": "test-refresh"}));
            ServerAction::Http {
                status: 200,
                body: json!({
                    "access_token": "rotated-access",
                    "refresh_token": "rotated-refresh",
                    "access_expires_at": "2099-12-08T00:00:00Z"
                })
                .to_string(),
            }
        }
        2 => {
            assert!(info.is_ws_upgrade);
            assert_eq!(info.authorization.as_deref(), Some("Bearer rotated-access"));
            ServerAction::Ws(Box::new(|mut conn| {
                let _ = conn.recv();
                conn.send_json(&json!({
                    "version": 1,
                    "type": "sync.caught_up",
                    "payload": { "head": 0 }
                }));
                let _ = conn.recv();
            }))
        }
        _ => panic!("unexpected connection {idx}"),
    });

    let cli = Cli::new("listen-4001");
    cli.configure(&url, None);
    let mut child = cli.spawn(&["listen"], None);
    let lines = stdout_lines(&mut child);
    let line = lines.recv_timeout(Duration::from_secs(5)).unwrap();
    assert_eq!(line, "caught up at 0");
    send_sigint(&child);
    let output = child.wait_with_output_timeout(Duration::from_secs(10));
    assert!(output.status.success());
    assert_eq!(cli.state()["session"]["refresh_token"], "rotated-refresh");
    thread.join().unwrap();
}

/// ADR-040 (`CE-043`, `PRO-020`): `read` keeps the session on `4012` and exits with status 3;
/// `4002` signs out.
#[test]
fn read_keeps_the_session_on_4012_and_clears_it_on_4002() {
    for (code, exit, message) in [(4012, 3, "replaced: "), (4002, 1, "session_revoked: ")] {
        let (url, thread) = start_server(1, move |_idx, info| {
            assert!(info.is_ws_upgrade);
            ServerAction::Ws(Box::new(move |mut conn| {
                assert!(matches!(conn.recv(), Some(WsMsg::Text(_))));
                conn.send_close(code);
                let _ = conn.recv();
            }))
        });

        let cli = Cli::new(&format!("read-{code}"));
        cli.configure(&url, Some(15));
        let before = cli.state();
        let output = cli.run(&["read", CONVERSATION, "5"], None);
        assert_eq!(output.status.code(), Some(exit));
        assert!(output.stdout.is_empty());
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(stderr.starts_with(message), "{stderr}");
        if code == 4012 {
            assert_eq!(cli.state(), before);
        } else {
            assert!(cli.state()["session"].is_null());
            assert!(cli.state()["event_cursor"].is_null());
        }
        thread.join().unwrap();
    }
}

/// One `POST /v1/auth/refresh` step that rotates `presented` to `n`.
fn rotate(info: &ws_support::RequestInfo, presented: &str, n: u32) -> ServerAction {
    assert!(!info.is_ws_upgrade);
    assert_eq!(info.path_and_query, "/v1/auth/refresh");
    assert_eq!(info.body, json!({ "refresh_token": presented }));
    ServerAction::Http {
        status: 200,
        body: json!({
            "access_token": format!("access-{n}"),
            "refresh_token": format!("refresh-{n}"),
            "access_expires_at": "2099-12-08T00:00:00Z"
        })
        .to_string(),
    }
}

/// One WebSocket step that reads `sync.hello`, then closes with `code`, or drops
/// the connection without a close frame when `code` is `None`.
fn ws_close(info: &ws_support::RequestInfo, bearer: &str, code: Option<u16>) -> ServerAction {
    assert!(info.is_ws_upgrade);
    assert_eq!(
        info.authorization.as_deref(),
        Some(format!("Bearer {bearer}").as_str())
    );
    ServerAction::Ws(Box::new(move |mut conn| {
        let _ = conn.recv();
        if let Some(code) = code {
            conn.send_close(code);
            let _ = conn.recv();
        }
    }))
}

/// ADR-042 (`CE-043`, `PRO-020`): the first `4001` only refreshes; the third later
/// rejection made with a refreshed token stops `listen` with `connection failed` and
/// exit status 4. A transient drop in between neither counts nor resets, and an
/// upgrade `401` counts like a `4001`. The latest rotated session and the cursor
/// stay saved, and nothing else is requested.
#[test]
fn listen_stops_after_three_post_refresh_rejections_and_keeps_session() {
    let requests = Arc::new(AtomicUsize::new(0));
    let seen = Arc::clone(&requests);
    // A ninth step only counts an unexpected request; shutdown wakes accept if unused.
    let (url, server) = start_stoppable_server(9, move |idx, info| {
        seen.fetch_add(1, Ordering::SeqCst);
        match idx {
            // First rejection: refresh only, no count.
            0 => ws_close(&info, "test-access", Some(4001)),
            1 => rotate(&info, "test-refresh", 1),
            // Count 1.
            2 => ws_close(&info, "access-1", Some(4001)),
            3 => rotate(&info, "refresh-1", 2),
            // A transient drop reuses the same token without a refresh or a count.
            4 => ws_close(&info, "access-2", None),
            // Count 2: the upgrade itself is rejected.
            5 => {
                assert!(info.is_ws_upgrade);
                assert_eq!(info.authorization.as_deref(), Some("Bearer access-2"));
                ServerAction::Http {
                    status: 401,
                    body: json!({"code": "unauthorized", "message": "expired"}).to_string(),
                }
            }
            6 => rotate(&info, "refresh-2", 3),
            // Count 3: stop.
            7 => ws_close(&info, "access-3", Some(4001)),
            _ => panic!("unexpected request {idx}: {}", info.path_and_query),
        }
    });

    let cli = Cli::new("listen-4001-bound");
    cli.configure(&url, Some(15));
    let output = cli.run(&["listen"], None);
    assert_eq!(output.status.code(), Some(4));
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        "connection failed\n"
    );
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.starts_with("can't connect: "), "{stderr}");
    assert!(stderr.contains("session is kept"), "{stderr}");
    assert!(!stderr.contains("revoked"), "{stderr}");
    assert_no_secrets(&output.stdout, &output.stderr);
    thread::sleep(Duration::from_millis(300));
    assert_eq!(
        requests.load(Ordering::SeqCst),
        8,
        "no request after the stop"
    );
    let state = cli.state();
    assert_eq!(state["session"]["access_token"], "access-3");
    assert_eq!(state["session"]["refresh_token"], "refresh-3");
    assert_eq!(state["event_cursor"], 15);
    server.shutdown();
}

/// ADR-042: `sync.caught_up` resets the count, so a rejection after it is a first
/// rejection again. Without the reset the stop would come at step 6. A second
/// rejection followed by recovery stays valid (the old one-refresh rule stopped it).
#[test]
fn listen_caught_up_resets_the_post_refresh_rejection_count() {
    let caught_up_then = |info: &ws_support::RequestInfo, bearer: &str, close: bool| {
        assert!(info.is_ws_upgrade);
        assert_eq!(
            info.authorization.as_deref(),
            Some(format!("Bearer {bearer}").as_str())
        );
        ServerAction::Ws(Box::new(move |mut conn| {
            let _ = conn.recv();
            conn.send_json(&json!({
                "version": 1, "type": "sync.caught_up", "payload": { "head": 0 }
            }));
            if close {
                conn.send_close(4001);
            }
            let _ = conn.recv();
        }))
    };
    let (url, server) = start_server(11, move |idx, info| match idx {
        0 => ws_close(&info, "test-access", Some(4001)),
        1 => rotate(&info, "test-refresh", 1),
        2 => ws_close(&info, "access-1", Some(4001)),
        3 => rotate(&info, "refresh-1", 2),
        // Caught up, then rejected: the count resets and this one only refreshes.
        4 => caught_up_then(&info, "access-2", true),
        5 => rotate(&info, "refresh-2", 3),
        6 => ws_close(&info, "access-3", Some(4001)),
        7 => rotate(&info, "refresh-3", 4),
        8 => ws_close(&info, "access-4", Some(4001)),
        9 => rotate(&info, "refresh-4", 5),
        10 => caught_up_then(&info, "access-5", false),
        _ => panic!("unexpected request {idx}: {}", info.path_and_query),
    });

    let cli = Cli::new("listen-4001-reset");
    cli.configure(&url, None);
    let mut child = cli.spawn(&["listen"], None);
    let lines = stdout_lines(&mut child);
    for _ in 0..2 {
        assert_eq!(
            lines.recv_timeout(Duration::from_secs(20)).unwrap(),
            "caught up at 0"
        );
    }
    send_sigint(&child);
    let output = child.wait_with_output_timeout(Duration::from_secs(10));
    assert!(output.status.success());
    assert_eq!(cli.state()["session"]["refresh_token"], "refresh-5");
    server.join().unwrap();
}

#[test]
fn listen_fetches_and_prints_message_body_and_handles_unavailable() {
    let (done_tx, done_rx) = mpsc::channel();
    let peer = "019b0000-0000-7000-8000-000000000011";
    let (url, server) = start_server(4, move |idx, info| match idx {
        0 => {
            assert!(info.is_ws_upgrade);
            assert_eq!(info.authorization.as_deref(), Some("Bearer test-access"));
            let done_tx = done_tx.clone();
            ServerAction::Ws(Box::new(move |mut conn| {
                let Some(WsMsg::Text(hello_raw)) = conn.recv() else {
                    panic!("expected sync.hello");
                };
                let hello: Value = serde_json::from_str(&hello_raw).unwrap();
                assert_eq!(hello["type"], "sync.hello");

                conn.send_json(&json!({
                    "version": 1,
                    "type": "event",
                    "payload": {
                        "event_seq": 1,
                        "event_type": "message.new",
                        "conversation_id": CONVERSATION,
                        "message_id": MESSAGE,
                        "sequence_number": 10
                    }
                }));
                let Some(WsMsg::Text(ack1)) = conn.recv() else {
                    panic!("expected ack 1");
                };
                assert_eq!(
                    serde_json::from_str::<Value>(&ack1).unwrap()["payload"]["cursor"],
                    1
                );

                conn.send_json(&json!({
                    "version": 1,
                    "type": "event",
                    "payload": {
                        "event_seq": 2,
                        "event_type": "message.new",
                        "conversation_id": CONVERSATION,
                        "message_id": MESSAGE,
                        "sequence_number": 11
                    }
                }));
                let Some(WsMsg::Text(ack2)) = conn.recv() else {
                    panic!("expected ack 2");
                };
                assert_eq!(
                    serde_json::from_str::<Value>(&ack2).unwrap()["payload"]["cursor"],
                    2
                );

                conn.send_json(&json!({
                    "version": 1,
                    "type": "event",
                    "payload": {
                        "event_seq": 3,
                        "event_type": "message.delivered",
                        "conversation_id": CONVERSATION,
                        "message_id": MESSAGE,
                        "sequence_number": 12
                    }
                }));
                let Some(WsMsg::Text(ack3)) = conn.recv() else {
                    panic!("expected ack 3");
                };
                assert_eq!(
                    serde_json::from_str::<Value>(&ack3).unwrap()["payload"]["cursor"],
                    3
                );

                conn.send_json(&json!({
                    "version": 1,
                    "type": "sync.caught_up",
                    "payload": { "head": 3 }
                }));
                done_tx.send(()).unwrap();
                let _ = conn.recv();
            }))
        }
        1 => {
            assert!(!info.is_ws_upgrade);
            assert_eq!(info.method, "GET");
            assert_eq!(
                info.path_and_query,
                format!("/v1/conversations/{CONVERSATION}/messages?before=11&limit=1")
            );
            assert_eq!(info.authorization.as_deref(), Some("Bearer test-access"));
            ServerAction::Http {
                status: 200,
                body: json!({
                    "messages": [{
                        "id": MESSAGE,
                        "sequence_number": 10,
                        "sender_id": peer,
                        "sender_device_id": DEVICE,
                        "client_message_id": SESSION,
                        "content_type": "text/plain",
                        "body": "Hello from peer",
                        "created_at": "2026-12-09T00:00:00Z",
                        "parked": false
                    }]
                })
                .to_string(),
            }
        }
        2 => {
            assert!(!info.is_ws_upgrade);
            assert_eq!(info.method, "GET");
            assert_eq!(
                info.path_and_query,
                format!("/v1/conversations/{CONVERSATION}/messages?before=12&limit=1")
            );
            ServerAction::Http {
                status: 500,
                body: json!({
                    "code": "internal",
                    "message": "secret-server-message"
                })
                .to_string(),
            }
        }
        3 => ServerAction::Http {
            status: 200,
            body: json!({"messages": []}).to_string(),
        },
        _ => panic!("unexpected connection {idx}"),
    });

    let cli = Cli::new("listen-body");
    cli.configure(&url, None);
    let mut child = cli.spawn(&["listen"], None);
    // Read stdout on a thread and wait for the CLI's own last line before stopping it: the
    // server's done signal only says the frame was sent, so on a slow machine the CLI can
    // still be printing it when SIGINT arrives.
    let mut stdout = BufReader::new(child.stdout.take().unwrap());
    let (line_tx, line_rx) = mpsc::channel();
    let reader = thread::spawn(move || {
        let mut out = String::new();
        loop {
            let mut line = String::new();
            if stdout.read_line(&mut line).unwrap() == 0 {
                break;
            }
            let caught_up = line == "caught up at 3\n";
            out.push_str(&line);
            if caught_up {
                break;
            }
        }
        let _ = line_tx.send(out);
    });
    done_rx.recv_timeout(Duration::from_secs(5)).unwrap();
    let out = line_rx.recv_timeout(Duration::from_secs(5)).unwrap();
    send_sigint(&child);
    let output = child.wait_with_output_timeout(Duration::from_secs(10));
    assert_no_secrets(out.as_bytes(), &output.stderr);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        out,
        format!(
            "event\t1\tmessage.new\t{CONVERSATION}\t#10\n  \
             them: Hello from peer\n\
             event\t2\tmessage.new\t{CONVERSATION}\t#11\n  \
             (message #11 unavailable)\n\
             event\t3\tmessage.delivered\t{CONVERSATION}\t#12\n\
             caught up at 3\n"
        )
    );
    reader.join().unwrap();
    server.join().unwrap();
}

/// `CE-043`, `PRO-020`: a `4002` close during `send` signs out at once; the session is
/// cleared without any `GET /v1/me` check (the fake server answers only the socket).
#[test]
fn send_clears_session_on_4002_without_checking_me() {
    let (url, thread) = start_server(1, |_idx, info| {
        assert!(info.is_ws_upgrade);
        ServerAction::Ws(Box::new(|mut conn| {
            let _ = conn.recv();
            conn.send_close(4002);
            let _ = conn.recv();
        }))
    });

    let cli = Cli::new("send-4002");
    cli.configure(&url, Some(15));
    let output = cli.run(&["send", CONVERSATION, "hello"], None);
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("revoked"));
    assert!(cli.state()["session"].is_null());
    assert!(cli.state()["event_cursor"].is_null());
    thread.join().unwrap();
}

/// ADR-040: `4012` during `send` keeps the saved session, is not retried, and exits with
/// status 3; it is never handled as the `4002` sign-out.
#[test]
fn send_keeps_session_on_4012_without_retrying() {
    let requests = Arc::new(AtomicUsize::new(0));
    let seen = Arc::clone(&requests);
    let (url, _server) = start_server(2, move |idx, info| {
        seen.fetch_add(1, Ordering::SeqCst);
        assert_eq!(idx, 0, "unexpected request {}", info.path_and_query);
        assert!(info.is_ws_upgrade);
        ServerAction::Ws(Box::new(|mut conn| {
            let _ = conn.recv();
            conn.send_close(4012);
            let _ = conn.recv();
        }))
    });

    let cli = Cli::new("send-4012");
    cli.configure(&url, Some(15));
    let before = cli.state();
    let output = cli.run(&["send", CONVERSATION, "hello"], None);
    assert_eq!(output.status.code(), Some(3));
    assert!(output.stdout.is_empty());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.starts_with("replaced: "), "{stderr}");
    thread::sleep(Duration::from_millis(300));
    assert_eq!(requests.load(Ordering::SeqCst), 1, "no retry or refresh");
    assert_eq!(cli.state(), before);
}

/// Finding 1: a confirmed credential rejection on refresh during `listen` clears the
/// saved session when it is still the same session, and never counts as `ConnectionFailed`.
#[test]
fn listen_clears_session_on_rejected_refresh() {
    for (name, status, code) in [
        ("listen-refresh-reused", 401, "token_reused"),
        ("listen-refresh-invalid-token", 400, "invalid_token"),
    ] {
        let (url, thread) = start_server(2, move |idx, info| match idx {
            0 => ws_close(&info, "test-access", Some(4001)),
            1 => {
                assert!(!info.is_ws_upgrade);
                assert_eq!(info.path_and_query, "/v1/auth/refresh");
                ServerAction::Http {
                    status,
                    body: json!({"code": code, "message": "secret-server-message"}).to_string(),
                }
            }
            _ => panic!("unexpected connection {idx}"),
        });

        let cli = Cli::new(name);
        cli.configure(&url, Some(15));
        let output = cli.run(&["listen"], None);
        assert!(!output.status.success());
        assert_ne!(output.status.code(), Some(3));
        assert_ne!(output.status.code(), Some(4));
        assert_no_secrets(&output.stdout, &output.stderr);
        assert!(
            cli.state()["session"].is_null(),
            "{code}: rejected refresh must clear the matching saved session"
        );
        assert!(
            cli.state()["event_cursor"].is_null(),
            "{code}: rejected refresh must clear the saved cursor with the session"
        );
        thread.join().unwrap();
    }
}

/// Finding 6: a transient refresh failure (`503`, `429`) retries with bounded reconnect
/// backoff and neither counts toward the three-failure bound nor resets it.
#[test]
fn listen_retries_transient_refresh_failure_without_counting_or_resetting() {
    let requests = Arc::new(AtomicUsize::new(0));
    let seen = Arc::clone(&requests);
    let (url, server) = start_stoppable_server(10, move |idx, info| {
        seen.fetch_add(1, Ordering::SeqCst);
        match idx {
            // First rejection: refresh only, no count. Transient 503 retries refresh.
            0 => ws_close(&info, "test-access", Some(4001)),
            1 => ServerAction::Http {
                status: 503,
                body: json!({"code": "internal", "message": "secret-server-message"}).to_string(),
            },
            2 => rotate(&info, "test-refresh", 1),
            // Count 1. Transient 429 retries refresh without resetting or double-counting.
            3 => ws_close(&info, "access-1", Some(4001)),
            4 => ServerAction::Http {
                status: 429,
                body: json!({"code": "rate_limited", "message": "secret-server-message"})
                    .to_string(),
            },
            5 => rotate(&info, "refresh-1", 2),
            // Count 2.
            6 => ws_close(&info, "access-2", Some(4001)),
            7 => rotate(&info, "refresh-2", 3),
            // Count 3: stop.
            8 => ws_close(&info, "access-3", Some(4001)),
            _ => panic!("unexpected request {idx}: {}", info.path_and_query),
        }
    });

    let cli = Cli::new("listen-refresh-transient");
    cli.configure(&url, Some(15));
    let output = cli.run(&["listen"], None);
    assert_eq!(output.status.code(), Some(4));
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        "connection failed\n"
    );
    assert_no_secrets(&output.stdout, &output.stderr);
    assert_eq!(requests.load(Ordering::SeqCst), 9);
    let state = cli.state();
    assert_eq!(state["session"]["access_token"], "access-3");
    assert_eq!(state["session"]["refresh_token"], "refresh-3");
    assert_eq!(state["event_cursor"], 15);
    server.shutdown();
}
