#![allow(clippy::unwrap_used, clippy::expect_used)]

mod support;

use relay_network::{ApiClient, Error};
use relay_protocol::http::*;
use serde_json::{Value, json};
use support::{Exchange, server};

const LOGIN: &str = include_str!("../../../docs/protocol/fixtures/http/login_response.json");
const REFRESH: &str = include_str!("../../../docs/protocol/fixtures/http/refresh_response.json");
const ID: &str = "019b0000-0000-7000-8000-000000000020";

#[tokio::test]
async fn deletion_preserves_the_contract_and_error_codes() {
    let body = AccountDeletionRequest {
        password: "private-password".into(),
    };
    let replies = [
        (200, r#"{"status":"deleted"}"#),
        (202, r#"{"status":"in_progress"}"#),
        (401, r#"{"code":"invalid_credentials","message":"wrong"}"#),
        (401, r#"{"code":"unauthorized","message":"unauthorized"}"#),
        (
            403,
            r#"{"code":"deletion_unavailable","message":"unavailable"}"#,
        ),
        (429, r#"{"code":"rate_limited","message":"limited"}"#),
        (404, ""),
    ];
    let (url, thread) = server(
        replies
            .into_iter()
            .map(|(status, response)| {
                exchange(
                    "POST",
                    "/v1/me/deletion",
                    json!(body),
                    Some("test-access"),
                    status,
                    response,
                )
            })
            .collect(),
    );
    let client = ApiClient::new(url).unwrap();
    assert_eq!(
        client.delete_account("test-access", &body).await.unwrap(),
        AccountDeletionStatus::Deleted
    );
    assert_eq!(
        client.delete_account("test-access", &body).await.unwrap(),
        AccountDeletionStatus::InProgress
    );
    for code in [
        HttpErrorCode::InvalidCredentials,
        HttpErrorCode::Unauthorized,
        HttpErrorCode::DeletionUnavailable,
        HttpErrorCode::RateLimited,
        HttpErrorCode::DeletionUnavailable,
    ] {
        assert!(
            matches!(client.delete_account("test-access", &body).await, Err(Error::Api(error)) if error.code == code)
        );
    }
    thread.join().unwrap();
}

#[tokio::test]
async fn deletion_lost_answer_is_not_retried() {
    use std::io::Read;
    use std::net::TcpListener;
    use std::time::Duration;
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let thread = std::thread::spawn(move || {
        let (mut socket, _) = listener.accept().unwrap();
        socket
            .set_read_timeout(Some(Duration::from_secs(2)))
            .unwrap();
        let mut request = [0; 4096];
        assert!(socket.read(&mut request).unwrap() > 0);
        drop(socket);
        listener
    });
    let client = ApiClient::new(url).unwrap();
    let result = client
        .delete_account(
            "test-access",
            &AccountDeletionRequest {
                password: "private-password".into(),
            },
        )
        .await;
    assert!(matches!(result, Err(Error::Transport)));
    let listener = thread.join().unwrap();
    listener.set_nonblocking(true).unwrap();
    assert_eq!(
        listener.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
}

#[tokio::test]
async fn deletion_connection_failure_is_distinct() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    drop(listener);
    let client = ApiClient::new(url).unwrap();
    assert!(matches!(
        client
            .delete_account(
                "test-access",
                &AccountDeletionRequest {
                    password: "private-password".into(),
                }
            )
            .await,
        Err(Error::Connect)
    ));
}

fn exchange(
    method: &'static str,
    path: &str,
    body: Value,
    access: Option<&'static str>,
    status: u16,
    response: &str,
) -> Exchange {
    Exchange {
        method,
        path: path.into(),
        body,
        access,
        status,
        response: response.into(),
    }
}

#[tokio::test]
async fn all_account_calls_use_shared_wire_contract_and_bearer_auth() {
    let register = RegisterRequest {
        handle: "alice".into(),
        email: "alice@example.test".into(),
        password: "test-password".into(),
    };
    let verify = VerifyEmailRequest {
        email: "alice@example.test".into(),
        code: "483920".into(),
        new_password: "new-correct-horse-battery-staple".into(),
        handle: None,
    };
    let resend = VerifyEmailResendRequest {
        email: "alice@example.test".into(),
    };
    let me = json!({
        "user_id": "019b0000-0000-7000-8000-000000000010",
        "handle": "alice",
        "email": "alice@example.test",
        "email_verified_at": "2026-12-08T09:59:00Z",
        "created_at": "2026-12-08T09:58:00Z",
    });
    let login = LoginRequest {
        handle: "alice".into(),
        password: "test-password".into(),
        device: DeviceInfo {
            platform: "android".into(),
            name: Some("relay-cli".into()),
        },
    };
    let refresh = RefreshRequest {
        refresh_token: "test-refresh".into(),
    };
    let reset = PasswordResetRequest {
        email: "alice@example.test".into(),
    };
    let confirm = PasswordResetConfirm {
        email: "alice@example.test".into(),
        code: "720145".into(),
        new_password: "test-new-password".into(),
    };
    let lookup = json!({"user_id": "019b0000-0000-7000-8000-000000000010", "handle": "alice"});
    let devices = json!({"devices": [{"id": ID, "platform": "android", "name": "relay-cli", "created_at": "2026-12-08T00:00:00Z", "last_seen_at": null, "current": true}]});
    let (url, thread) = server(vec![
        exchange("POST", "/v1/auth/register", json!(register), None, 202, ""),
        exchange(
            "POST",
            "/v1/auth/verify-email",
            json!(verify),
            None,
            204,
            "",
        ),
        exchange(
            "POST",
            "/v1/auth/verify-email/resend",
            json!(resend),
            None,
            202,
            "",
        ),
        exchange("POST", "/v1/auth/login", json!(login), None, 200, LOGIN),
        exchange(
            "GET",
            "/v1/me",
            Value::Null,
            Some("test-access"),
            200,
            &me.to_string(),
        ),
        exchange(
            "POST",
            "/v1/auth/refresh",
            json!(refresh),
            None,
            200,
            REFRESH,
        ),
        exchange(
            "POST",
            "/v1/auth/logout",
            Value::Null,
            Some("test-access"),
            204,
            "",
        ),
        exchange(
            "POST",
            "/v1/auth/password-reset/request",
            json!(reset),
            None,
            202,
            "",
        ),
        exchange(
            "POST",
            "/v1/auth/password-reset/confirm",
            json!(confirm),
            None,
            204,
            "",
        ),
        exchange(
            "GET",
            "/v1/devices",
            Value::Null,
            Some("test-access"),
            200,
            &devices.to_string(),
        ),
        exchange(
            "DELETE",
            &format!("/v1/devices/{ID}"),
            Value::Null,
            Some("test-access"),
            204,
            "",
        ),
        exchange(
            "GET",
            "/v1/users/by-handle/alice",
            Value::Null,
            Some("test-access"),
            200,
            &lookup.to_string(),
        ),
    ]);
    let api = ApiClient::new(url).unwrap();
    api.register(&register).await.unwrap();
    api.verify_email(&verify).await.unwrap();
    api.resend_verification(&resend).await.unwrap();
    assert_eq!(
        api.login(&login).await.unwrap(),
        serde_json::from_str::<LoginResponse>(LOGIN).unwrap()
    );
    assert_eq!(
        api.me("test-access").await.unwrap(),
        serde_json::from_value::<MeResponse>(me).unwrap()
    );
    assert_eq!(
        api.refresh(&refresh).await.unwrap(),
        serde_json::from_str::<RefreshResponse>(REFRESH).unwrap()
    );
    api.logout("test-access").await.unwrap();
    api.request_password_reset(&reset).await.unwrap();
    api.confirm_password_reset(&confirm).await.unwrap();
    assert_eq!(
        api.list_devices("test-access").await.unwrap(),
        serde_json::from_value::<DeviceListResponse>(devices).unwrap()
    );
    api.revoke_device("test-access", ID.parse().unwrap())
        .await
        .unwrap();
    assert_eq!(
        api.lookup_user("test-access", "alice").await.unwrap(),
        serde_json::from_value::<UserLookupResponse>(lookup).unwrap()
    );
    thread.join().unwrap();
}

#[tokio::test]
async fn errors_decode_catalog_codes_and_discard_untrusted_bodies() {
    let cases = [
        (
            401,
            r#"{"code":"invalid_credentials","message":"secret-server-body"}"#,
            Some(HttpErrorCode::InvalidCredentials),
        ),
        (
            409,
            r#"{"code":"device_limit","message":"secret-server-body"}"#,
            Some(HttpErrorCode::DeviceLimit),
        ),
        (500, "secret-server-body", None),
        (
            401,
            r#"{"code":"future_code","message":"secret-server-body"}"#,
            None,
        ),
        (200, r#"{"access_token":"secret-server-body"}"#, None),
    ];
    let (url, thread) = server(
        cases
            .iter()
            .map(|(status, body, _)| {
                exchange(
                    "GET",
                    "/v1/devices",
                    Value::Null,
                    Some("test-access"),
                    *status,
                    body,
                )
            })
            .collect(),
    );
    let api = ApiClient::new(url.clone()).unwrap();
    for (status, _, code) in cases {
        let error = api.list_devices("test-access").await.unwrap_err();
        assert!(!format!("{error:?} {error}").contains("secret"));
        assert!(!format!("{error:?} {error}").contains(&url));
        if let Some(code) = code {
            assert!(matches!(error, Error::Api(e) if e.status == status && e.code == code));
        } else {
            assert!(matches!(error, Error::Decode));
        }
    }
    thread.join().unwrap();
}

#[tokio::test]
async fn lookup_cannot_inject_path_query_or_fragment() {
    let (url, thread) = server(vec![exchange(
        "GET",
        "/v1/users/by-handle/alice%2Fbob%3Ftoken=secret%23fragment",
        Value::Null,
        Some("test-access"),
        404,
        r#"{"code":"not_found","message":"not found"}"#,
    )]);
    let result = ApiClient::new(url)
        .unwrap()
        .lookup_user("test-access", "alice/bob?token=secret#fragment")
        .await;
    assert!(matches!(result, Err(Error::Api(e)) if e.code == HttpErrorCode::NotFound));
    thread.join().unwrap();
}

#[tokio::test]
async fn verify_email_sends_new_password_and_optional_handle_and_preserves_distinct_errors() {
    let secret_pw_1 = "chosen-secret-pass-1";
    let secret_pw_2 = "chosen-secret-pass-2";
    let req_without_handle = VerifyEmailRequest {
        email: "alice@example.test".into(),
        code: "483920".into(),
        new_password: secret_pw_1.into(),
        handle: None,
    };
    let req_with_handle = VerifyEmailRequest {
        email: "alice@example.test".into(),
        code: "483920".into(),
        new_password: secret_pw_2.into(),
        handle: Some("alice_2".into()),
    };
    let (url, thread) = server(vec![
        exchange(
            "POST",
            "/v1/auth/verify-email",
            json!({
                "email": "alice@example.test",
                "code": "483920",
                "new_password": secret_pw_1
            }),
            None,
            204,
            "",
        ),
        exchange(
            "POST",
            "/v1/auth/verify-email",
            json!({
                "email": "alice@example.test",
                "code": "483920",
                "new_password": secret_pw_2,
                "handle": "alice_2"
            }),
            None,
            409,
            r#"{"code":"handle_taken","message":"secret-body"}"#,
        ),
        exchange(
            "POST",
            "/v1/auth/verify-email",
            json!({
                "email": "alice@example.test",
                "code": "483920",
                "new_password": secret_pw_2,
                "handle": "alice_2"
            }),
            None,
            400,
            r#"{"code":"invalid_code","message":"secret-body"}"#,
        ),
        exchange(
            "POST",
            "/v1/auth/verify-email",
            json!({
                "email": "alice@example.test",
                "code": "483920",
                "new_password": secret_pw_2,
                "handle": "alice_2"
            }),
            None,
            400,
            r#"{"code":"invalid_request","message":"secret-body"}"#,
        ),
    ]);
    let api = ApiClient::new(url).unwrap();
    api.verify_email(&req_without_handle).await.unwrap();
    for expected_code in [
        HttpErrorCode::HandleTaken,
        HttpErrorCode::InvalidCode,
        HttpErrorCode::InvalidRequest,
    ] {
        let err = api.verify_email(&req_with_handle).await.unwrap_err();
        let text = format!("{err:?} {err}");
        assert!(!text.contains(secret_pw_2));
        assert!(!text.contains("483920"));
        assert!(!text.contains("alice@example.test"));
        assert!(!text.contains("secret-body"));
        let expected_status = if expected_code == HttpErrorCode::HandleTaken {
            409
        } else {
            400
        };
        assert!(
            matches!(err, Error::Api(e) if e.status == expected_status && e.code == expected_code),
            "unexpected error for {expected_code:?}: {err:?}"
        );
    }
    thread.join().unwrap();
}

#[tokio::test]
async fn redirects_are_not_followed_and_transport_errors_are_redacted() {
    use std::{
        io::{BufRead, BufReader, Write},
        net::TcpListener,
        thread,
    };
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let target = TcpListener::bind("127.0.0.1:0").unwrap();
    let location = format!("http://{}/secret-redirect", target.local_addr().unwrap());
    let thread = thread::spawn(move || {
        let (mut socket, _) = listener.accept().unwrap();
        let mut reader = BufReader::new(&mut socket);
        loop {
            let mut line = String::new();
            assert!(reader.read_line(&mut line).unwrap() > 0);
            if line == "\r\n" {
                break;
            }
        }
        write!(socket, "HTTP/1.1 307 Temporary Redirect\r\nLocation: {location}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").unwrap();
    });
    let result = ApiClient::new(url.clone())
        .unwrap()
        .list_devices("test-access")
        .await;
    assert!(matches!(result, Err(Error::Decode)));
    target.set_nonblocking(true).unwrap();
    assert_eq!(
        target.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
    thread.join().unwrap();
    let error = ApiClient::new(url.clone())
        .unwrap()
        .list_devices("secret-access")
        .await
        .unwrap_err();
    assert!(matches!(error, Error::Transport));
    assert!(!format!("{error:?} {error}").contains(&url));
    assert!(!format!("{error:?} {error}").contains("secret-access"));
}
