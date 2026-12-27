use super::*;
use serde_json::{Value, json};

fn valid() -> Value {
    json!({"format": 1, "offer": {"version":"1.2.3-rc.1", "build":7, "min_sdk":24,
        "news":["Hello"], "files": {"universal":{"name":"relay-v1.2.3-rc.1-android.apk", "size":42, "sha256":"a".repeat(64)},
        "arm64-v8a":{"name":"relay-v1.2.3-rc.1-android-arm64-v8a.apk", "size":43, "sha256":"b".repeat(64)}}}})
}
fn parse(value: &Value) -> Result<Announcement, CheckError> {
    parse_announcement(&serde_json::to_vec(value).unwrap())
}

#[test]
fn validates_fields_and_ignores_unknown_fields() {
    assert!(parse(&valid()).is_ok());
    let mut value = valid();
    value["extra"] = json!(true);
    value["offer"]["files"]["future"] = json!({"anything": true});
    assert!(parse(&value).is_ok());
    value["offer"] = Value::Null;
    assert!(parse(&value).unwrap().offer.is_none());
    let mut value = valid();
    value.as_object_mut().unwrap().remove("offer");
    assert!(parse(&value).is_err());
    for (path, bad) in [
        ("format", json!(2)),
        ("version", json!("1.2")),
        ("version", json!("1.2.3-")),
        ("build", json!(0)),
        ("build", json!(1000)),
        ("min_sdk", json!(23)),
        ("min_sdk", json!(100)),
        ("news", json!(["a", "b", "c"])),
        ("news", json!([""])),
        ("news", json!(["a\n"])),
        ("news", json!(["\u{202e}"])),
        ("news", json!(["\u{2066}"])),
        ("name", json!("../relay-v1.2.3-rc.1-android.apk")),
        ("name", json!("relay-v1.2.3-rc.1-android\\x.apk")),
        ("name", json!("relay-v1.2.4-android.apk")),
        ("size", json!(0)),
        ("size", json!(314572801)),
        ("sha256", json!("A".repeat(64))),
        ("sha256", json!("a".repeat(63))),
    ] {
        let mut value = valid();
        match path {
            "format" => value[path] = bad,
            "name" | "size" | "sha256" => value["offer"]["files"]["universal"][path] = bad,
            _ => value["offer"][path] = bad,
        }
        assert!(parse(&value).is_err(), "accepted bad {path}");
    }
    for field in ["version", "build", "min_sdk", "news", "files"] {
        let mut value = valid();
        value["offer"].as_object_mut().unwrap().remove(field);
        assert!(parse(&value).is_err(), "missing {field}");
    }
    for field in ["name", "size", "sha256"] {
        let mut value = valid();
        value["offer"]["files"]["arm64-v8a"]
            .as_object_mut()
            .unwrap()
            .remove(field);
        assert!(parse(&value).is_err(), "missing {field}");
    }
    let mut value = valid();
    value["offer"]["files"]
        .as_object_mut()
        .unwrap()
        .remove("universal");
    assert!(parse(&value).is_err());
}

#[test]
fn unknown_format_with_valid_offer_is_rejected() {
    let mut value = valid();
    value["format"] = json!(2);
    assert!(parse(&value).is_err());
}

#[test]
fn selects_build_sdk_and_type() {
    let announcement = parse(&valid()).unwrap();
    assert_eq!(select(&announcement, 7, 24, &[]), Update::NothingNewer);
    assert_eq!(select(&announcement, 8, 24, &[]), Update::NothingNewer);
    assert_eq!(select(&announcement, 6, 23, &[]), Update::AndroidTooOld);
    let Update::Offer(offer) = select(&announcement, 6, 24, &["x86_64".into(), "arm64-v8a".into()])
    else {
        panic!("offer")
    };
    assert_eq!(offer.size, 43);
    assert_eq!(
        offer.download_path,
        "v1.2.3-rc.1/relay-v1.2.3-rc.1-android-arm64-v8a.apk"
    );
    let Update::Offer(offer) = select(&announcement, 6, 24, &["unknown".into()]) else {
        panic!("offer")
    };
    assert_eq!(offer.size, 42);
}

fn server(
    response: Vec<u8>,
    delay: std::time::Duration,
) -> (
    String,
    Client,
    std::sync::mpsc::Receiver<String>,
    rustls::pki_types::CertificateDer<'static>,
) {
    use std::{
        io::{Read, Write},
        net::TcpListener,
        sync::Arc,
    };
    crate::ensure_rustls_provider();
    let rcgen::CertifiedKey { cert, signing_key } =
        rcgen::generate_simple_self_signed(vec!["127.0.0.1".into()]).unwrap();
    let mut roots = rustls::RootCertStore::empty();
    roots.add(cert.der().clone()).unwrap();
    let client = client(Duration::from_secs(10), Some(roots)).unwrap();
    let config = rustls::ServerConfig::builder()
        .with_no_client_auth()
        .with_single_cert(vec![cert.der().clone()], signing_key.into())
        .unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let Ok((mut stream, _)) = listener.accept() else {
            return;
        };
        let Ok(mut tls) = rustls::ServerConnection::new(Arc::new(config)) else {
            return;
        };
        while tls.is_handshaking() {
            if tls.complete_io(&mut stream).is_err() {
                return;
            }
        }
        let mut buffer = [0; 4096];
        while !tls.wants_write() {
            if tls.complete_io(&mut stream).is_err() {
                return;
            }
            if let Ok(n) = tls.reader().read(&mut buffer)
                && n > 0
            {
                let _ = tx.send(String::from_utf8_lossy(&buffer[..n]).into_owned());
                break;
            }
        }
        std::thread::sleep(delay);
        let _ = tls.writer().write_all(&response);
        tls.send_close_notify();
        let _ = tls.complete_io(&mut stream);
    });
    (
        format!("https://127.0.0.1:{port}/updates/android.json"),
        client,
        rx,
        cert.der().clone(),
    )
}

fn response(status: &str, headers: &str, body: &[u8]) -> Vec<u8> {
    let mut result =
        format!("HTTP/1.1 {status}\r\n{headers}Connection: close\r\n\r\n").into_bytes();
    result.extend_from_slice(body);
    result
}

#[tokio::test]
async fn https_privacy_status_and_limits() {
    let body = serde_json::to_vec(&valid()).unwrap();
    let (url, client, request, _) = server(response("200 OK", "", &body), Duration::ZERO);
    assert!(fetch(&url, &client).await.is_ok());
    let request = request
        .recv_timeout(Duration::from_secs(1))
        .unwrap()
        .to_ascii_lowercase();
    assert!(request.starts_with("get /updates/android.json http/1.1\r\n"));
    assert!(!request.contains("authorization:"));
    assert!(!request.contains("cookie:"));
    assert!(!request.lines().next().unwrap().contains('?'));
    for status in [
        "302 Found",
        "404 Not Found",
        "429 Too Many Requests",
        "500 Internal Server Error",
    ] {
        let (url, client, _, _) = server(
            response(status, "Location: https://example.com/\r\n", &body),
            Duration::ZERO,
        );
        assert!(fetch(&url, &client).await.is_err(), "{status}");
    }
    for size in [LIMIT, LIMIT + 1] {
        let mut padded = body.clone();
        padded.resize(size, b' ');
        for headers in [
            String::new(),
            format!("Content-Length: {size}\r\n"),
            format!("Content-Length: {}\r\n", size + 1),
        ] {
            let (url, client, _, _) = server(response("200 OK", &headers, &padded), Duration::ZERO);
            let result = fetch(&url, &client).await;
            if size == LIMIT
                && (headers.is_empty() || headers == format!("Content-Length: {size}\r\n"))
            {
                assert!(result.is_ok());
            } else {
                assert!(result.is_err());
            }
        }
    }
    let (url, _, _, cert) = server(response("200 OK", "", &body), Duration::from_secs(1));
    let mut roots = rustls::RootCertStore::empty();
    roots.add(cert).unwrap();
    let client = super::client(Duration::from_millis(250), Some(roots)).unwrap();
    assert!(fetch(&url, &client).await.is_err());
    let (url, _, _, _) = server(response("200 OK", "", &body), Duration::ZERO);
    assert!(check(&url).await.is_err());
    for url in [
        "http://127.0.0.1/",
        "https://user@example.com/",
        "https://@example.com/",
        "https://example.com/?a=b",
        "https://example.com/#x",
    ] {
        assert!(check(url).await.is_err());
    }
}

#[tokio::test]
async fn content_length_framing_hides_extra_bytes_but_requires_a_complete_file() {
    let body = serde_json::to_vec(&valid()).unwrap();
    let mut oversized = body.clone();
    oversized.resize(LIMIT + 1, b' ');
    for length in [body.len() - 1, body.len()] {
        let (url, client, _, _) = server(
            response(
                "200 OK",
                &format!("Content-Length: {length}\r\n"),
                &oversized,
            ),
            Duration::ZERO,
        );
        let result = fetch(&url, &client).await;
        if length == body.len() {
            assert!(matches!(
                select(&result.unwrap(), 0, 24, &[]),
                Update::Offer(_)
            ));
        } else {
            assert!(result.is_err());
        }
    }
}

#[tokio::test]
async fn client_refuses_http_even_when_server_would_reply() {
    use std::{
        io::{Read, Write},
        net::TcpListener,
    };

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    std::thread::spawn(move || {
        if let Ok((mut stream, _)) = listener.accept() {
            let _ = stream.read(&mut [0; 4096]);
            let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n");
        }
    });
    let (_, client, _, _) = server(Vec::new(), Duration::ZERO);
    assert!(
        client
            .get(format!("http://{address}/"))
            .send()
            .await
            .is_err()
    );
}

#[tokio::test]
async fn redirect_never_contacts_a_trusted_target() {
    let body = serde_json::to_vec(&valid()).unwrap();
    let (target, _, requests, target_cert) = server(response("200 OK", "", &body), Duration::ZERO);
    let (url, _, _, source_cert) = server(
        response("302 Found", &format!("Location: {target}\r\n"), &[]),
        Duration::ZERO,
    );
    let mut roots = rustls::RootCertStore::empty();
    roots.add(source_cert).unwrap();
    roots.add(target_cert).unwrap();
    let client = client(Duration::from_secs(10), Some(roots)).unwrap();
    assert!(fetch(&url, &client).await.is_err());
    assert!(matches!(
        requests.recv_timeout(Duration::from_millis(300)),
        Err(std::sync::mpsc::RecvTimeoutError::Timeout)
    ));
}
