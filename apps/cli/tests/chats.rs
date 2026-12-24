#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "../../../crates/relay-network/tests/support/mod.rs"]
mod support;

use serde_json::{Value, json};
use std::{
    fs,
    path::PathBuf,
    process::{Command, Output, Stdio},
};
use support::{Exchange, server};

const USER: &str = "019b0000-0000-7000-8000-000000000010";
const PEER: &str = "019b0000-0000-7000-8000-000000000021";
const DEVICE: &str = "019b0000-0000-7000-8000-000000000020";
const SESSION: &str = "019b0000-0000-7000-8000-000000000030";
const CONVERSATION: &str = "019b0000-0000-7000-8000-000000000100";
const OTHER_CONVERSATION: &str = "019b0000-0000-7000-8000-000000000101";
// `relay_protocol::http::paths::conversation_messages_path` builds this path.
const MESSAGES_PATH: &str = "/v1/conversations/019b0000-0000-7000-8000-000000000100/messages";

struct Cli {
    dir: PathBuf,
}

impl Cli {
    fn new(name: &str) -> Self {
        Self {
            dir: PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!(
                "../../.scratch/n1-cli-{name}-{}",
                std::process::id()
            )),
        }
    }

    fn run(&self, args: &[&str]) -> Output {
        let output = Command::new(env!("CARGO_BIN_EXE_relay"))
            .args(args)
            .env("RELAY_CONFIG_DIR", &self.dir)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap()
            .wait_with_output()
            .unwrap();
        let text = format!(
            "{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        for secret in ["test-access", "test-refresh", "secret-server-message"] {
            assert!(!text.contains(secret), "CLI leaked a test secret");
        }
        output
    }

    fn ok(&self, args: &[&str]) -> String {
        let output = self.run(args);
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8(output.stdout).unwrap()
    }

    fn sign_in(&self) {
        let mut state = self.state();
        state["session"] = json!({
            "access_token": "test-access",
            "refresh_token": "test-refresh",
            "user_id": USER,
            "device_id": DEVICE,
            "session_id": SESSION,
            "access_expires_at": "2099-12-08T00:00:00Z",
        });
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

fn exchange(
    method: &'static str,
    path: &str,
    body: Value,
    access: Option<&'static str>,
    status: u16,
    response: Value,
) -> Exchange {
    Exchange {
        method,
        path: path.into(),
        body,
        access,
        status,
        response: if response.is_null() {
            String::new()
        } else {
            response.to_string()
        },
    }
}

fn conversation(id: &str, handle: &str, last_sequence: u64, created_at: &str) -> Value {
    json!({
        "id": id,
        "kind": "direct",
        "peer": {"user_id": PEER, "handle": handle},
        "last_sequence": last_sequence,
        "created_at": created_at,
    })
}

fn message(
    sequence: u64,
    sender_id: &str,
    body: Option<&str>,
    parked: bool,
    created_at: &str,
) -> Value {
    // Parked messages omit `body` on the wire (ADR-027 §4).
    let mut message = json!({
        "id": "019b0000-0000-7000-8000-000000000200",
        "sequence_number": sequence,
        "sender_id": sender_id,
        "sender_device_id": DEVICE,
        "client_message_id": "019b0000-0000-7000-8000-000000000030",
        "content_type": "text/plain",
        "created_at": created_at,
        "parked": parked,
    });
    if let Some(body) = body {
        message["body"] = json!(body);
    }
    message
}

#[test]
fn open_reports_new_for_201_and_existing_for_200() {
    for (name, status, created) in [
        ("chats-open-new", 201u16, "new"),
        ("chats-open-existing", 200u16, "existing"),
    ] {
        let (url, thread) = server(vec![exchange(
            "POST",
            "/v1/conversations/direct",
            json!({"handle": "bob"}),
            Some("test-access"),
            status,
            json!({"conversation": conversation(CONVERSATION, "bob", 0, "2026-12-08T12:00:00Z")}),
        )]);
        let cli = Cli::new(name);
        cli.ok(&["server", &url]);
        cli.sign_in();
        assert_eq!(
            cli.ok(&["open", "bob"]),
            format!("{CONVERSATION}\tbob\t{created}\n")
        );
        thread.join().unwrap();
    }
}

#[test]
fn open_with_an_unknown_handle_fails_with_the_friendly_message() {
    let (url, thread) = server(vec![exchange(
        "POST",
        "/v1/conversations/direct",
        json!({"handle": "missing"}),
        Some("test-access"),
        404,
        json!({"code": "not_found", "message": "secret-server-message"}),
    )]);
    let cli = Cli::new("chats-open-missing");
    cli.ok(&["server", &url]);
    cli.sign_in();
    let output = cli.run(&["open", "missing"]);
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stdout).is_empty());
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("user, device or chat was not found.")
    );
    thread.join().unwrap();
}

#[test]
fn chats_lists_rows_in_server_order_then_offers_the_next_page() {
    let (url, thread) = server(vec![
        exchange(
            "GET",
            "/v1/conversations?limit=50",
            Value::Null,
            Some("test-access"),
            200,
            json!({
                "conversations": [
                    conversation(OTHER_CONVERSATION, "carol", 12, "2026-12-08T13:00:00Z"),
                    conversation(CONVERSATION, "bob", 7, "2026-12-08T12:00:00Z"),
                ],
                "next_cursor": "cursor-2",
            }),
        ),
        exchange(
            "GET",
            "/v1/conversations?limit=50&cursor=cursor-2",
            Value::Null,
            Some("test-access"),
            200,
            json!({"conversations": [conversation(CONVERSATION, "bob", 7, "2026-12-08T12:00:00Z")]}),
        ),
    ]);
    let cli = Cli::new("chats-list");
    cli.ok(&["server", &url]);
    cli.sign_in();
    assert_eq!(
        cli.ok(&["chats"]),
        format!(
            "{OTHER_CONVERSATION}\tcarol\t12\t2026-12-08T13:00:00Z\n{CONVERSATION}\tbob\t7\t2026-12-08T12:00:00Z\nmore: relay chats cursor-2\n"
        )
    );
    assert_eq!(
        cli.ok(&["chats", "cursor-2"]),
        format!("{CONVERSATION}\tbob\t7\t2026-12-08T12:00:00Z\n")
    );
    thread.join().unwrap();
}

#[test]
fn chats_with_no_conversations_explains_how_to_start_one() {
    let (url, thread) = server(vec![exchange(
        "GET",
        "/v1/conversations?limit=50",
        Value::Null,
        Some("test-access"),
        200,
        json!({"conversations": []}),
    )]);
    let cli = Cli::new("chats-empty");
    cli.ok(&["server", &url]);
    cli.sign_in();
    assert_eq!(
        cli.ok(&["chats"]),
        "No chats yet. Start one with: relay open <handle>\n"
    );
    thread.join().unwrap();
}

#[test]
fn history_prints_the_oldest_page_first_with_senders_parked_and_escaped_bodies() {
    let (url, thread) = server(vec![
        exchange(
            "GET",
            &format!("{MESSAGES_PATH}?limit=50"),
            Value::Null,
            Some("test-access"),
            200,
            json!({
                // The server answers newest-first; the CLI prints oldest-first.
                "messages": [
                    message(3, USER, Some("line\nbreak\u{1b}[31mred"), false, "2026-12-08T12:00:03Z"),
                    message(2, PEER, None, true, "2026-12-08T12:00:02Z"),
                    message(1, PEER, Some("Hello"), false, "2026-12-08T12:00:01Z"),
                ],
                "next_before": 1,
            }),
        ),
        exchange(
            "GET",
            "/v1/conversations?limit=50",
            Value::Null,
            Some("test-access"),
            200,
            json!({"conversations": [conversation(CONVERSATION, "bob", 3, "2026-12-08T12:00:00Z")]}),
        ),
    ]);
    let cli = Cli::new("chats-history");
    cli.ok(&["server", &url]);
    cli.sign_in();
    let output = cli.ok(&["history", CONVERSATION]);
    assert_eq!(
        output,
        format!(
            "#1\t2026-12-08T12:00:01Z\tthem\tHello\t-\n\
             #2\t2026-12-08T12:00:02Z\tthem\t[removed]\t-\n\
             #3\t2026-12-08T12:00:03Z\tme\tline\\nbreak\\u{{1b}}[31mred\tsent\n\
             more: relay history {CONVERSATION} 1\n"
        )
    );
    assert!(
        !output.contains('\u{1b}'),
        "raw escape reached the terminal"
    );
    thread.join().unwrap();
}

#[test]
fn history_without_a_body_shows_a_placeholder_and_pages_backwards_with_before() {
    let (url, thread) = server(vec![
        exchange(
            "GET",
            &format!("{MESSAGES_PATH}?limit=50"),
            Value::Null,
            Some("test-access"),
            200,
            json!({
                "messages": [
                    message(1, USER, None, false, "2026-12-08T12:00:01Z"),
                ],
                "next_before": 4,
            }),
        ),
        exchange(
            "GET",
            "/v1/conversations?limit=50",
            Value::Null,
            Some("test-access"),
            200,
            json!({"conversations": [conversation(CONVERSATION, "bob", 3, "2026-12-08T12:00:00Z")]}),
        ),
        exchange(
            "GET",
            &format!("{MESSAGES_PATH}?before=4&limit=50"),
            Value::Null,
            Some("test-access"),
            200,
            json!({
                "messages": [
                    message(2, PEER, Some("Hi"), false, "2026-12-08T12:00:02Z"),
                    message(1, PEER, Some("Hello"), false, "2026-12-08T12:00:01Z"),
                ],
            }),
        ),
        exchange(
            "GET",
            "/v1/conversations?limit=50",
            Value::Null,
            Some("test-access"),
            200,
            json!({"conversations": [conversation(CONVERSATION, "bob", 3, "2026-12-08T12:00:00Z")]}),
        ),
    ]);
    let cli = Cli::new("chats-history-before");
    cli.ok(&["server", &url]);
    cli.sign_in();
    assert_eq!(
        cli.ok(&["history", CONVERSATION]),
        format!(
            "#1\t2026-12-08T12:00:01Z\tme\t[no content]\tsent\n\
             more: relay history {CONVERSATION} 4\n"
        )
    );
    assert_eq!(
        cli.ok(&["history", CONVERSATION, "4"]),
        "#1\t2026-12-08T12:00:01Z\tthem\tHello\t-\n\
         #2\t2026-12-08T12:00:02Z\tthem\tHi\t-\n"
    );
    thread.join().unwrap();
}

#[test]
fn history_uses_paginated_confirmed_peer_cursors() {
    let mut summary = conversation(CONVERSATION, "bob", 4, "2026-12-08T12:00:00Z");
    summary["peer_delivered_sequence"] = json!(2);
    summary["peer_read_sequence"] = json!(3);
    let (url, thread) = server(vec![
        exchange(
            "GET",
            &format!("{MESSAGES_PATH}?limit=50"),
            Value::Null,
            Some("test-access"),
            200,
            json!({"messages": [message(1, USER, Some("a"), false, "t"), message(2, USER, Some("b"), false, "t"), message(3, USER, Some("c"), false, "t"), message(4, USER, Some("d"), false, "t"), message(5, PEER, Some("e"), false, "t")]}),
        ),
        exchange(
            "GET",
            "/v1/conversations?limit=50",
            Value::Null,
            Some("test-access"),
            200,
            json!({"conversations": [], "next_cursor": "next"}),
        ),
        exchange(
            "GET",
            "/v1/conversations?limit=50&cursor=next",
            Value::Null,
            Some("test-access"),
            200,
            json!({"conversations": [summary]}),
        ),
    ]);
    let cli = Cli::new("history-receipts");
    cli.ok(&["server", &url]);
    cli.sign_in();
    assert_eq!(
        cli.ok(&["history", CONVERSATION]),
        "#1\tt\tme\ta\tread\n#2\tt\tme\tb\tread\n#3\tt\tme\tc\tread\n#4\tt\tme\td\tsent\n#5\tt\tthem\te\t-\n"
    );
    thread.join().unwrap();
}

#[test]
fn history_remains_available_when_summary_page_fails() {
    let (url, thread) = server(vec![
        exchange(
            "GET",
            &format!("{MESSAGES_PATH}?limit=50"),
            Value::Null,
            Some("test-access"),
            200,
            json!({"messages": [message(1, USER, Some("a"), false, "t")]}),
        ),
        exchange(
            "GET",
            "/v1/conversations?limit=50",
            Value::Null,
            Some("test-access"),
            500,
            Value::Null,
        ),
    ]);
    let cli = Cli::new("history-receipts-unavailable");
    cli.ok(&["server", &url]);
    cli.sign_in();
    let output = cli.run(&["history", CONVERSATION]);
    assert!(output.status.success());
    assert_eq!(
        String::from_utf8(output.stdout).unwrap(),
        "#1\tt\tme\ta\t-\n"
    );
    assert_eq!(
        String::from_utf8(output.stderr).unwrap(),
        "receipt status unavailable\n"
    );
    thread.join().unwrap();
}

#[test]
fn history_rejects_bad_ids_and_bad_sequences_without_touching_the_network() {
    // Zero exchanges: a request would either panic the server thread or close the socket.
    let (url, thread) = server(Vec::new());
    let cli = Cli::new("chats-usage");
    cli.ok(&["server", &url]);
    cli.sign_in();
    for args in [
        &["history", "not-a-uuid"][..],
        &["history", CONVERSATION, "abc"][..],
        &["history", CONVERSATION, "0"][..],
    ] {
        let output = cli.run(args);
        assert!(!output.status.success(), "{}", args.join(" "));
        assert!(
            String::from_utf8_lossy(&output.stderr).contains("invalid command; run relay help"),
            "{}",
            args.join(" ")
        );
    }
    thread.join().unwrap();
}
