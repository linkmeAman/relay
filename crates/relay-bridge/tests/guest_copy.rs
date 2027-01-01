//! Guest play needs no engine, and its progress only reaches the account it was meant for (ADR-083).
#![allow(clippy::unwrap_used)]

use relay_bridge::api::{
    chat::chat_configure,
    guest::{
        guest_clear, guest_copy_to_account, guest_game, guest_open, guest_progress, guest_save,
    },
    together::campfire_open,
};
use relay_core::{EngineConfig, EngineRuntime, StoredSession};
use std::io::{BufRead, BufReader, Write};

const FIRST: &str = "00000000-0000-0000-0000-000000000001";
const SECOND: &str = "00000000-0000-0000-0000-000000000002";

const EARLIER: &str = "00000000-0000-0000-0000-000000000010";
const SESSION: &str = "00000000-0000-0000-0000-000000000011";

fn session(user: &str, session: &str) -> StoredSession {
    StoredSession {
        user_id: user.parse().unwrap(),
        device_id: "00000000-0000-0000-0000-000000000003".parse().unwrap(),
        session_id: session.parse().unwrap(),
        refresh_token: "first".into(),
    }
}

/// A server that refreshes every session and knows nothing else.
fn server() -> String {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    std::thread::spawn(move || {
        for mut socket in listener.incoming().flatten() {
            std::thread::spawn(move || {
                let mut head = String::new();
                let mut reader = BufReader::new(&mut socket);
                while reader.read_line(&mut head).unwrap_or(0) > 0 && !head.ends_with("\r\n\r\n") {}
                let (status, body) = if head.starts_with("POST /v1/auth/refresh ") {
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
    format!("http://{address}")
}

async fn refused(server: &str, user: &str, session: &str) {
    let error = guest_copy_to_account(server.into(), user.into(), session.into())
        .await
        .unwrap_err();
    assert_eq!(error.code, "not_signed_in");
}

#[tokio::test]
async fn guest_progress_reaches_only_the_account_it_was_meant_for() {
    let dir = std::env::temp_dir().join(format!("relay-guest-copy-{}", std::process::id()));
    let path = dir.to_string_lossy().into_owned();
    guest_open(path.clone(), vec![4; 32]).await.unwrap();
    let mut cells = guest_game("p-1-6".into()).await.unwrap().cells;
    cells.replace_range(0..1, "x");
    guest_save("p-1-6".into(), cells.clone(), 1).await.unwrap();
    let progress = guest_progress().await.unwrap();
    assert_eq!((progress.solved, progress.started), (0, 1));
    assert!(!progress.new_for_account);
    let url = server();
    refused(&url, FIRST, SESSION).await;

    let engine = EngineRuntime::start(EngineConfig {
        server_url: url.clone(),
        platform: "android".into(),
        device_name: None,
    })
    .unwrap();
    assert!(!guest_progress().await.unwrap().new_for_account);
    refused(&url, FIRST, SESSION).await;
    let account = engine.account().unwrap();
    account.restore(session(FIRST, EARLIER)).await.unwrap();
    // The person agreed in the session before this one, of the same account.
    account.restore(session(FIRST, SESSION)).await.unwrap();
    // Signed in, but the account's store is not known yet: no answer instead of "nothing new".
    let error = guest_progress().await.unwrap_err();
    assert_eq!(error.code, "chat_not_configured");
    chat_configure(path.clone(), vec![9; 32]).await.unwrap();
    assert!(guest_progress().await.unwrap().new_for_account);
    refused(&url, FIRST, EARLIER).await;
    refused(&url, SECOND, SESSION).await;
    refused("https://other.invalid", FIRST, SESSION).await;
    assert!(guest_progress().await.unwrap().new_for_account);
    guest_copy_to_account(url.clone(), FIRST.into(), SESSION.into())
        .await
        .unwrap();
    assert!(!guest_progress().await.unwrap().new_for_account);
    assert_eq!(campfire_open("p-1-6".into()).await.unwrap().cells, cells);

    // The first account was asked for, but the second one is active by now.
    account
        .restore(session(SECOND, "00000000-0000-0000-0000-000000000012"))
        .await
        .unwrap();
    refused(&url, FIRST, SESSION).await;
    assert!(guest_progress().await.unwrap().new_for_account);

    // Signing out leaves the guest's own puzzles alone.
    let _ = account.logout().await;
    let progress = guest_progress().await.unwrap();
    assert_eq!(progress.started, 1);
    assert!(!progress.new_for_account);

    // Guest play goes on without the engine. Both end here: a store in use on another thread
    // while the process exits crashes it.
    std::thread::spawn(move || engine.shutdown().unwrap())
        .join()
        .unwrap();
    assert_eq!(guest_game("p-1-6".into()).await.unwrap().cells, cells);
    guest_clear(path).await.unwrap();
    std::fs::remove_dir_all(dir).unwrap();
}
