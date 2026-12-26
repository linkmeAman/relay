#![allow(clippy::unwrap_used, clippy::panic)]

mod support;

use relay_network::ApiClient;
use serde_json::Value;
use support::{Exchange, accept, server};

fn read_headers(stream: &mut std::net::TcpStream) {
    use std::io::Read;
    let mut headers = Vec::new();
    let mut byte = [0];
    while !headers.ends_with(b"\r\n\r\n") {
        stream.read_exact(&mut byte).unwrap();
        headers.push(byte[0]);
        assert!(headers.len() <= 8192);
    }
}

#[tokio::test]
async fn old_status_route_is_unavailable() {
    let (url, server) = server(vec![Exchange {
        method: "GET",
        path: "/v1/matching/status".into(),
        body: Value::Null,
        access: Some("access"),
        status: 404,
        response: String::new(),
    }]);
    let client = ApiClient::new(url).unwrap();
    assert!(client.taste_status("access").await.unwrap().is_none());
    server.join().unwrap();
}

#[tokio::test]
async fn taste_route_errors_preserve_stale_and_unavailable_codes() {
    use relay_network::Error;
    use relay_protocol::{http::HttpErrorCode, taste::PausedRequest};
    let id = "00000000-0000-0000-0000-000000000001".parse().unwrap();
    let (url, server) = server(vec![
        Exchange {
            method: "PUT",
            path: "/v1/matching/membership/00000000-0000-0000-0000-000000000001/paused".into(),
            body: serde_json::json!({"generation": 1, "paused": true}),
            access: Some("access"),
            status: 409,
            response: r#"{"code":"stale","message":"rejected"}"#.into(),
        },
        Exchange {
            method: "GET",
            path: "/v1/matching/introduction".into(),
            body: Value::Null,
            access: Some("access"),
            status: 403,
            response: r#"{"code":"matching_unavailable","message":"rejected"}"#.into(),
        },
    ]);
    let client = ApiClient::new(url).unwrap();
    assert!(
        matches!(client.taste_paused("access", id, &PausedRequest { generation: 1, paused: true }).await, Err(Error::Api(e)) if e.code == HttpErrorCode::Stale)
    );
    assert!(
        matches!(client.taste_introduction("access").await, Err(Error::Api(e)) if e.code == HttpErrorCode::MatchingUnavailable)
    );
    server.join().unwrap();
}

#[tokio::test]
async fn oversized_and_wrong_format_pictures_are_rejected() {
    use relay_network::Error;
    use std::{io::Write, net::TcpListener, time::Duration};
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let thread = std::thread::spawn(move || {
        for body in [vec![b'x'; 300 * 1024 + 1], b"not an image".to_vec()] {
            let mut stream = accept(&listener);
            stream
                .set_write_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            read_headers(&mut stream);
            write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            )
            .unwrap();
            let _ = stream.write_all(&body);
        }
    });
    let client = ApiClient::new(url).unwrap();
    let hash = "0".repeat(64);
    let place = client.picture_place().await.unwrap();
    assert!(matches!(
        client.taste_picture(&place, "access", &hash).await,
        Err(Error::Decode)
    ));
    assert!(matches!(
        client.taste_picture(&place, "access", &hash).await,
        Err(Error::Decode)
    ));
    thread.join().unwrap();
}

#[tokio::test]
async fn slow_picture_times_out() {
    use relay_network::Error;
    use std::{io::Write, net::TcpListener, time::Duration};
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let (started, received) = tokio::sync::oneshot::channel();
    let (release, wait) = std::sync::mpsc::channel();
    let thread = std::thread::spawn(move || {
        let mut stream = accept(&listener);
        read_headers(&mut stream);
        stream
            .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 4\r\nConnection: close\r\n\r\n")
            .unwrap();
        started.send(()).unwrap();
        let _ = wait.recv_timeout(Duration::from_secs(5));
    });
    let client = ApiClient::new(url).unwrap();
    let place = client.picture_place().await.unwrap();
    let picture = tokio::spawn(async move {
        client
            .taste_picture(&place, "access", &"0".repeat(64))
            .await
    });
    tokio::time::timeout(Duration::from_secs(5), received)
        .await
        .unwrap()
        .unwrap();
    tokio::time::pause();
    tokio::time::advance(Duration::from_secs(16)).await;
    tokio::task::yield_now().await;
    tokio::time::resume();
    assert!(matches!(
        tokio::time::timeout(Duration::from_secs(5), picture)
            .await
            .unwrap()
            .unwrap(),
        Err(Error::Transport)
    ));
    release.send(()).unwrap();
    thread.join().unwrap();
}

#[tokio::test]
async fn only_two_pictures_download_at_once() {
    let client = ApiClient::new("http://127.0.0.1:9".into()).unwrap();
    let first = client.picture_place().await.unwrap();
    let _second = client.picture_place().await.unwrap();
    let third = client.picture_place();
    tokio::pin!(third);
    tokio::select! {
        biased;
        _ = &mut third => panic!("a third place was given out"),
        _ = std::future::ready(()) => {}
    }
    drop(first);
    tokio::time::timeout(std::time::Duration::from_secs(5), third)
        .await
        .unwrap()
        .unwrap();
}

#[test]
fn picture_hash_uses_sha256() {
    assert_eq!(
        relay_network::taste::picture_hash(b"abc"),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
}
