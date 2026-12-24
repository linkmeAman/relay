//! Local bridge operations remain available while authenticated HTTP is stalled.
#![allow(clippy::unwrap_used)]

use relay_bridge::api::{
    account::account_me_cached,
    chat::{chat_configure, chat_conversations, chat_mark_read, chat_pending, chat_send},
};
use relay_core::{EngineConfig, EngineRuntime, StoredSession};
use std::{
    io::{BufRead, BufReader, Write},
    net::TcpListener,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};
use tokio::sync::oneshot;

#[test]
fn local_bridge_calls_finish_while_me_holds_the_session() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let stop = Arc::new(AtomicBool::new(false));
    let stopped = stop.clone();
    let (entered, received) = oneshot::channel();
    let entered = Arc::new(Mutex::new(Some(entered)));
    let (release, released) = std::sync::mpsc::channel();
    let released = Arc::new(Mutex::new(Some(released)));
    let server = std::thread::spawn(move || {
        while let Ok((mut socket, _)) = listener.accept() {
            if stopped.load(Ordering::SeqCst) {
                break;
            }
            let entered = entered.clone();
            let released = released.clone();
            std::thread::spawn(move || {
                socket
                    .set_read_timeout(Some(Duration::from_secs(10)))
                    .unwrap();
                let mut reader = BufReader::new(&mut socket);
                let mut line = String::new();
                if reader.read_line(&mut line).is_err() {
                    return;
                }
                let path = line.split_whitespace().nth(1).unwrap_or("").to_owned();
                loop {
                    line.clear();
                    if reader.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" {
                        break;
                    }
                }
                if path == "/v1/me" {
                    if let Some(entered) = entered.lock().unwrap().take() {
                        let _ = entered.send(());
                    }
                    if let Some(released) = released.lock().unwrap().take() {
                        let _ = released.recv_timeout(Duration::from_secs(10));
                    }
                }
                let (status, body) = if path == "/v1/auth/refresh" {
                    (
                        "200 OK",
                        r#"{"access_token":"access","refresh_token":"replacement","access_expires_at":"2099-01-01T00:00:00Z"}"#,
                    )
                } else {
                    ("404 Not Found", "")
                };
                let _ = write!(
                    socket,
                    "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
            });
        }
    });
    let directory = std::env::temp_dir().join(format!("relay-bridge-lock-{}", std::process::id()));
    std::fs::create_dir_all(&directory).unwrap();
    let engine = EngineRuntime::start(EngineConfig {
        server_url: format!("http://{address}"),
        platform: "android".into(),
        device_name: None,
    })
    .unwrap();
    let runner = engine.clone();
    let path = directory.to_string_lossy().into_owned();
    let (done, completed) = std::sync::mpsc::channel();
    engine.spawn(async move {
        chat_configure(path, vec![9; 32]).await.unwrap();
        let account = runner.account().unwrap();
        account
            .restore(StoredSession {
                user_id: "00000000-0000-0000-0000-000000000001".parse().unwrap(),
                device_id: "00000000-0000-0000-0000-000000000002".parse().unwrap(),
                session_id: "00000000-0000-0000-0000-000000000003".parse().unwrap(),
                refresh_token: "first".into(),
            })
            .await
            .unwrap();
        let request = tokio::spawn(async move { account.me().await });
        tokio::time::timeout(Duration::from_secs(5), received)
            .await
            .unwrap()
            .unwrap();
        let local = async {
            let id = "00000000-0000-0000-0000-000000000010".to_owned();
            assert!(chat_conversations().await.unwrap().is_empty());
            assert!(account_me_cached().await.unwrap().is_none());
            chat_mark_read(id.clone(), 1).await.unwrap();
            let sent = chat_send(id.clone(), "hello".into()).await.unwrap();
            assert!(
                chat_pending(id)
                    .await
                    .unwrap()
                    .iter()
                    .any(|row| row.client_message_id == sent)
            );
        };
        tokio::time::timeout(Duration::from_secs(5), local)
            .await
            .unwrap();
        release.send(()).unwrap();
        let _ = request.await;
        done.send(()).unwrap();
    });
    completed.recv_timeout(Duration::from_secs(15)).unwrap();
    engine.shutdown().unwrap();
    stop.store(true, Ordering::SeqCst);
    let _ = std::net::TcpStream::connect(address);
    server.join().unwrap();
    std::fs::remove_dir_all(directory).unwrap();
}
