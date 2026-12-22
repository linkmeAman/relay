//! Integration tests for `account_verify_email` across `relay-bridge` and `relay-core`.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use relay_bridge::api::account::{account_verify_email, account_whoami};
use relay_core::{EngineConfig, EngineRuntime};
use serde_json::{Value, json};
use std::{
    io::{BufRead, BufReader, Read, Write},
    net::TcpListener,
    thread,
    time::Duration,
};

struct Exchange {
    body: Value,
    status: u16,
    response: &'static str,
}

fn spawn_verify_server(exchanges: Vec<Exchange>) -> (String, thread::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let handle = thread::spawn(move || {
        for exchange in exchanges {
            let (mut socket, _) = listener.accept().unwrap();
            socket
                .set_read_timeout(Some(Duration::from_secs(10)))
                .unwrap();
            let mut reader = BufReader::new(&mut socket);
            let mut line = String::new();
            reader.read_line(&mut line).unwrap();
            assert_eq!(line.trim_end(), "POST /v1/auth/verify-email HTTP/1.1");
            let mut length = 0;
            loop {
                line.clear();
                assert!(reader.read_line(&mut line).unwrap() > 0);
                if line == "\r\n" {
                    break;
                }
                if let Some((key, value)) = line.trim_end().split_once(':')
                    && key.eq_ignore_ascii_case("content-length")
                {
                    length = value.trim().parse::<usize>().unwrap();
                }
            }
            let mut raw = vec![0; length];
            reader.read_exact(&mut raw).unwrap();
            let body: Value = serde_json::from_slice(&raw).unwrap();
            assert_eq!(body, exchange.body);
            write!(
                socket,
                "HTTP/1.1 {} Test\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                exchange.status,
                exchange.response.len(),
                exchange.response
            )
            .unwrap();
        }
    });
    (format!("http://{addr}"), handle)
}

#[test]
fn verify_email_propagates_fields_and_distinct_errors_without_leaking_password() {
    let pw_1 = "chosen-bridge-pass-1";
    let pw_2 = "chosen-bridge-pass-2";
    let (server_url, server_thread) = spawn_verify_server(vec![
        Exchange {
            body: json!({
                "email": "alice@example.test",
                "code": "483920",
                "new_password": pw_1
            }),
            status: 204,
            response: "",
        },
        Exchange {
            body: json!({
                "email": "alice@example.test",
                "code": "483920",
                "new_password": pw_2,
                "handle": "alice_2"
            }),
            status: 409,
            response: r#"{"code":"handle_taken","message":"secret-server-detail"}"#,
        },
        Exchange {
            body: json!({
                "email": "alice@example.test",
                "code": "483920",
                "new_password": pw_2,
                "handle": "alice_2"
            }),
            status: 400,
            response: r#"{"code":"invalid_code","message":"secret-server-detail"}"#,
        },
        Exchange {
            body: json!({
                "email": "alice@example.test",
                "code": "483920",
                "new_password": pw_2,
                "handle": "alice_2"
            }),
            status: 400,
            response: r#"{"code":"invalid_request","message":"secret-server-detail"}"#,
        },
        Exchange {
            body: json!({
                "email": "alice@example.test",
                "code": "483920",
                "new_password": pw_2,
                "handle": "alice_2"
            }),
            status: 204,
            response: "",
        },
    ]);

    let engine = EngineRuntime::start(EngineConfig {
        server_url,
        platform: "android".into(),
        device_name: None,
    })
    .unwrap();
    let (done, completion) = std::sync::mpsc::channel();
    engine.spawn(async move {
        account_verify_email(
            "alice@example.test".into(),
            "483920".into(),
            pw_1.into(),
            None,
        )
        .await
        .unwrap();

        for expected in ["handle_taken", "invalid_code", "invalid_request"] {
            let err = account_verify_email(
                "alice@example.test".into(),
                "483920".into(),
                pw_2.into(),
                Some("alice_2".into()),
            )
            .await
            .unwrap_err();
            assert_eq!(err.code, expected);
            let rendered = format!("{err:?} {err}");
            assert!(!rendered.contains(pw_2));
            assert!(!rendered.contains("483920"));
            assert!(!rendered.contains("alice@example.test"));
            assert!(!rendered.contains("secret-server-detail"));
        }

        account_verify_email(
            "alice@example.test".into(),
            "483920".into(),
            pw_2.into(),
            Some("alice_2".into()),
        )
        .await
        .unwrap();

        assert_eq!(account_whoami().await.unwrap_err().code, "not_signed_in");
        done.send(()).unwrap();
    });
    completion.recv_timeout(Duration::from_secs(5)).unwrap();
    engine.shutdown().unwrap();
    server_thread.join().unwrap();
}
