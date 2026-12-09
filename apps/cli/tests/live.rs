#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

#[path = "support/ws.rs"]
mod ws_support;

use std::{
    fs,
    io::{BufRead, BufReader, Read, Write},
    net::TcpListener,
    path::PathBuf,
    process::{Child, Command, Output, Stdio},
    sync::mpsc,
    thread,
    time::Duration,
};

use serde_json::{Value, json};
use ws_support::{ServerAction, WsMsg, start_server};

const USER: &str = "019b0000-0000-7000-8000-000000000010";
const DEVICE: &str = "019b0000-0000-7000-8000-000000000020";
const SESSION: &str = "019b0000-0000-7000-8000-000000000030";
const CONVERSATION: &str = "019b0000-0000-7000-8000-000000000100";
const MESSAGE: &str = "019b0000-0000-7000-8000-000000000200";

struct Cli {
    dir: PathBuf,
}

impl Cli {
    fn new(name: &str) -> Self {
        Self {
            dir: PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!(
                "../../.scratch/cl3-cli-{name}-{}",
                std::process::id()
            )),
        }
    }

    fn spawn(&self, args: &[&str], stdin_text: Option<&str>) -> Child {
        let mut child = Command::new(env!("CARGO_BIN_EXE_relay"))
            .args(args)
            .env("RELAY_CONFIG_DIR", &self.dir)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        if let Some(input) = stdin_text {
            child
                .stdin
                .take()
                .unwrap()
                .write_all(input.as_bytes())
                .unwrap();
        }
        child
    }

    fn run(&self, args: &[&str], stdin_text: Option<&str>) -> Output {
        let output = self.spawn(args, stdin_text).wait_with_output().unwrap();
        assert_no_secrets(&output.stdout, &output.stderr);
        output
    }

    fn ok(&self, args: &[&str], stdin_text: Option<&str>) -> String {
        let output = self.run(args, stdin_text);
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8(output.stdout).unwrap()
    }

    fn configure(&self, server_url: &str, event_cursor: Option<u64>) {
        self.ok(&["server", server_url], None);
        let mut state = self.state();
        state["session"] = json!({
            "access_token": "test-access",
            "refresh_token": "test-refresh",
            "user_id": USER,
            "device_id": DEVICE,
            "session_id": SESSION,
            "access_expires_at": "2099-12-08T00:00:00Z",
        });
        if let Some(cursor) = event_cursor {
            state["event_cursor"] = json!(cursor);
        }
        fs::write(self.dir.join("session.json"), state.to_string()).unwrap();
    }

    fn state(&self) -> Value {
        serde_json::from_slice(&fs::read(self.dir.join("session.json")).unwrap()).unwrap()
    }
}

impl Drop for Cli {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

fn assert_no_secrets(stdout: &[u8], stderr: &[u8]) {
    let combined = format!(
        "{}{}",
        String::from_utf8_lossy(stdout),
        String::from_utf8_lossy(stderr)
    );
    for secret in [
        "test-access",
        "test-refresh",
        "rotated-access",
        "rotated-refresh",
        "secret-server-message",
    ] {
        assert!(!combined.contains(secret), "CLI leaked a test secret");
    }
}

fn send_sigint(child: &Child) {
    let status = Command::new("kill")
        .args(["-INT", &child.id().to_string()])
        .status()
        .unwrap();
    assert!(status.success());
}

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
    assert!(stderr.contains("You are not in that chat."));
    thread.join().unwrap();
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
    let output = child.wait_with_output().unwrap();
    assert_no_secrets(&output.stdout, &output.stderr);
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
    let mut reader = BufReader::new(child2.stdout.take().unwrap());
    let mut line = String::new();
    reader.read_line(&mut line).unwrap();
    assert_eq!(line, "caught up at 3\n");
    send_sigint(&child2);
    let status = child2.wait().unwrap();
    assert!(status.success());
    let mut stderr = Vec::new();
    child2
        .stderr
        .take()
        .unwrap()
        .read_to_end(&mut stderr)
        .unwrap();
    assert_no_secrets(line.as_bytes(), &stderr);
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
    let mut reader = BufReader::new(child.stdout.take().unwrap());
    let mut line = String::new();
    reader.read_line(&mut line).unwrap();
    assert_eq!(line, "caught up at 0\n");
    send_sigint(&child);
    let status = child.wait().unwrap();
    assert!(status.success());
    let mut stderr = Vec::new();
    child
        .stderr
        .take()
        .unwrap()
        .read_to_end(&mut stderr)
        .unwrap();
    assert_no_secrets(line.as_bytes(), &stderr);
    assert_eq!(cli.state()["session"]["refresh_token"], "rotated-refresh");
    thread.join().unwrap();
}

#[test]
fn listen_handles_sync_reset_required_and_reconnects_at_zero() {
    let (url, thread) = start_server(2, |idx, info| {
        assert!(info.is_ws_upgrade);
        ServerAction::Ws(Box::new(move |mut conn| {
            let Some(WsMsg::Text(hello_raw)) = conn.recv() else {
                panic!("expected sync.hello");
            };
            let hello: Value = serde_json::from_str(&hello_raw).unwrap();
            if idx == 0 {
                assert_eq!(hello["payload"]["cursor"], 99);
                conn.send_json(&json!({
                    "version": 1,
                    "type": "sync.reset_required",
                    "payload": {}
                }));
            } else {
                assert_eq!(hello["payload"]["cursor"], 0);
                conn.send_json(&json!({
                    "version": 1,
                    "type": "sync.caught_up",
                    "payload": { "head": 5 }
                }));
            }
            let _ = conn.recv();
        }))
    });

    let cli = Cli::new("listen-reset");
    cli.configure(&url, Some(99));
    let mut child = cli.spawn(&["listen"], None);
    let mut reader = BufReader::new(child.stdout.take().unwrap());
    let mut out = String::new();
    reader.read_line(&mut out).unwrap();
    reader.read_line(&mut out).unwrap();
    assert_eq!(
        out,
        "History reset required: run `relay chats` and `relay history`; cursor reset to head.\n\
         caught up at 5\n"
    );
    send_sigint(&child);
    let status = child.wait().unwrap();
    assert!(status.success());
    let mut stderr = Vec::new();
    child
        .stderr
        .take()
        .unwrap()
        .read_to_end(&mut stderr)
        .unwrap();
    assert_no_secrets(out.as_bytes(), &stderr);
    assert_eq!(cli.state()["event_cursor"], 0);
    thread.join().unwrap();
}

#[test]
fn listen_fetches_and_prints_message_body_and_handles_unavailable() {
    let (done_tx, done_rx) = mpsc::channel();
    let peer = "019b0000-0000-7000-8000-000000000011";
    let (url, server) = start_server(3, move |idx, info| match idx {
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
    let status = child.wait().unwrap();
    let mut stderr = Vec::new();
    child
        .stderr
        .take()
        .unwrap()
        .read_to_end(&mut stderr)
        .unwrap();
    assert_no_secrets(out.as_bytes(), &stderr);
    assert!(status.success(), "{}", String::from_utf8_lossy(&stderr));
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
