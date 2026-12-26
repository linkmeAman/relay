#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::{
    net::SocketAddr,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};

use pasetors::{
    keys::{AsymmetricKeyPair, Generate},
    version4::V4,
};
use relay_domain::{DeviceId, SessionId, UserId, UuidV7Generator};
use relay_server::{
    config::{DatabaseConfig, MatchingAccess},
    infrastructure::postgres::{
        self, PgUnitOfWork, conversations::PgConversationRepository, ports::PgAuthPorts,
        taste::PgTasteRepository, users::PgUserRepository,
    },
    modules::{
        auth::{
            ACCESS_TOKEN_LIFETIME, AccessClaims, AuthService, PasswordHasherPool, TokenKeyring,
            email::{EmailError, EmailSender, OutgoingEmail},
            hash_token,
        },
        taste::TasteService,
        users::UserService,
    },
    transport::{
        http::{
            self,
            rate_limit::{HttpRateLimits, LOGIN_RATE, REGISTRATION_RATE, WS_CONNECT_RATE},
            state::AppState,
        },
        ws::{ConnectionRegistry, kicker::RegistryKicker},
    },
};
use serde_json::{Value, json};
use sqlx::PgPool;
use testcontainers_modules::{
    postgres::Postgres,
    testcontainers::{ImageExt, runners::AsyncRunner},
};
use time::OffsetDateTime;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

struct UnusedEmail;
impl EmailSender for UnusedEmail {
    async fn send(&self, _: OutgoingEmail) -> Result<(), EmailError> {
        Err(EmailError::Delivery)
    }
}

async fn insert_user(pool: &PgPool, handle: &str) -> UserId {
    let id = UserId(Uuid::now_v7());
    sqlx::query(
        "INSERT INTO users (id, handle, email, password_hash, email_verified_at)
         VALUES ($1, $2, $3, 'hash', now())",
    )
    .bind(id.0)
    .bind(handle)
    .bind(format!("{handle}@example.com"))
    .execute(pool)
    .await
    .unwrap();
    id
}

async fn issue_token(pool: &PgPool, keys: &TokenKeyring, user: UserId) -> (String, DeviceId) {
    let device = DeviceId(Uuid::now_v7());
    let session = SessionId(Uuid::now_v7());
    let now = OffsetDateTime::now_utc();
    sqlx::query("INSERT INTO devices (id, user_id, platform) VALUES ($1, $2, 'ios')")
        .bind(device.0)
        .bind(user.0)
        .execute(pool)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO sessions (id, device_id, family_id, refresh_token_hash, expires_at)
         VALUES ($1, $2, $3, $4, $5)",
    )
    .bind(session.0)
    .bind(device.0)
    .bind(Uuid::now_v7())
    .bind(hash_token(&session.to_string()).as_slice())
    .bind(now + time::Duration::days(1))
    .execute(pool)
    .await
    .unwrap();
    let access = keys
        .issue(&AccessClaims {
            user_id: user,
            device_id: device,
            session_id: session,
            issued_at: now,
            expires_at: now + ACCESS_TOKEN_LIFETIME,
        })
        .unwrap();
    (access, device)
}

async fn send_http(
    address: SocketAddr,
    token: Option<&str>,
    method: &str,
    path: &str,
    body: &str,
) -> (u16, String, String) {
    let mut stream = tokio::net::TcpStream::connect(address).await.unwrap();
    let auth = token
        .map(|t| format!("Authorization: Bearer {t}\r\n"))
        .unwrap_or_default();
    let content_headers = if body.is_empty() {
        String::new()
    } else {
        format!(
            "Content-Type: application/json\r\nContent-Length: {}\r\n",
            body.len()
        )
    };
    let wire = format!(
        "{method} {path} HTTP/1.1\r\nHost: localhost\r\n{auth}{content_headers}Connection: close\r\n\r\n{body}"
    );
    stream.write_all(wire.as_bytes()).await.unwrap();
    let mut response = String::new();
    tokio::time::timeout(
        Duration::from_secs(10),
        stream.read_to_string(&mut response),
    )
    .await
    .unwrap()
    .unwrap();
    let (head, resp_body) = response.split_once("\r\n\r\n").unwrap();
    let status = head.split_whitespace().nth(1).unwrap().parse().unwrap();
    (status, head.to_owned(), resp_body.to_owned())
}

fn json_body(raw: &str) -> Value {
    serde_json::from_str(raw).unwrap()
}

#[tokio::test]
async fn taste_http_membership_cards_answers_stale_refusal_and_delist() {
    let container = Postgres::default()
        .with_tag("17-alpine")
        .start()
        .await
        .unwrap();
    let db_url = format!(
        "postgres://postgres:postgres@{}:{}/postgres",
        container.get_host().await.unwrap(),
        container.get_host_port_ipv4(5432).await.unwrap()
    );
    let db_config =
        DatabaseConfig::from_env(|k| (k == "RELAY_DATABASE_URL").then(|| db_url.clone())).unwrap();
    let pool = postgres::connect_pool(&db_config).await.unwrap();
    postgres::run_migrations(&pool).await.unwrap();
    let matching_pool = postgres::connect_matching_pool(&db_config).await.unwrap();

    let alice = insert_user(&pool, "taste_alice").await;
    let bob = insert_user(&pool, "taste_bob").await;
    let charlie = insert_user(&pool, "taste_charlie").await;

    let pair = AsymmetricKeyPair::<V4>::generate().unwrap();
    let keys = TokenKeyring::new(
        "taste-http".into(),
        vec![("taste-http".into(), pair.secret.clone())],
    )
    .unwrap();
    let auth_keys = TokenKeyring::new(
        "taste-http".into(),
        vec![("taste-http".into(), pair.secret)],
    )
    .unwrap();
    let (alice_token, _) = issue_token(&pool, &keys, alice).await;
    let (bob_token, _) = issue_token(&pool, &keys, bob).await;
    let (charlie_token, _) = issue_token(&pool, &keys, charlie).await;

    let card_1 = Uuid::now_v7();
    let card_2 = Uuid::now_v7();
    let card_3_withdrawn = Uuid::now_v7();
    let card_4_fr = Uuid::now_v7();
    for (id, pos, lang, withdrawn) in [
        (card_1, 1_i32, "en", false),
        (card_2, 2, "en", false),
        (card_3_withdrawn, 3, "en", true),
        (card_4_fr, 4, "fr", false),
    ] {
        sqlx::query(
            "INSERT INTO taste_cards (id, position, language, description, picture_hash, rights_record, withdrawn_at)
             VALUES ($1, $2, $3, 'desc', $4, 'rights', CASE WHEN $5 THEN now() ELSE NULL END)",
        )
        .bind(id)
        .bind(pos)
        .bind(lang)
        .bind(&[0xab_u8; 32][..])
        .bind(withdrawn)
        .execute(&pool)
        .await
        .unwrap();
    }

    let taste = Arc::new(TasteService::new(
        PgUnitOfWork::new(matching_pool.clone()),
        PgTasteRepository,
        PgConversationRepository,
        UserService::new(PgUserRepository::new(matching_pool.clone())),
        UuidV7Generator,
    ));
    let auth = Arc::new(AuthService::new(
        PgAuthPorts::new(
            pool.clone(),
            UnusedEmail,
            RegistryKicker::new(ConnectionRegistry::default()),
        ),
        PasswordHasherPool::new(2),
        auth_keys,
        "http://127.0.0.1".into(),
    ));

    let cancel = CancellationToken::new();
    let spawn_server = |own: String, testers: String| {
        let mut state = AppState::new(Arc::clone(&auth)).with_taste(taste.clone());
        state.matching = MatchingAccess::from_env(|key| match key {
            "RELAY_MATCHING" => Some("true".into()),
            "RELAY_MATCHING_OWN_ACCOUNTS" => Some(own.clone()),
            "RELAY_MATCHING_TESTERS" => Some(testers.clone()),
            _ => None,
        })
        .unwrap();
        let router = http::apply_matching_gate(
            http::router(state.clone())
                .merge(http::taste_router(state.clone(), Arc::clone(&taste))),
            state,
        );
        let cancel = cancel.clone();
        async move {
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let address = listener.local_addr().unwrap();
            let task = tokio::spawn(http::serve(listener, router, cancel));
            (address, task)
        }
    };

    let (addr, server_task) =
        spawn_server(format!("{},{}", alice.0, bob.0), charlie.0.to_string()).await;

    // 1. Initial status & membership.
    let (s, _, body) = send_http(addr, Some(&alice_token), "GET", "/v1/matching/status", "").await;
    assert_eq!(s, 200);
    assert_eq!(json_body(&body), json!({"available": true}));

    let (s, _, body) = send_http(
        addr,
        Some(&alice_token),
        "GET",
        "/v1/matching/membership",
        "",
    )
    .await;
    assert_eq!(s, 200);
    assert_eq!(
        json_body(&body),
        json!({"membership": null, "newest": null, "refused": false, "answered": 0})
    );

    // 2. Join, check status now returns membership_id.
    let valid_profile = json!({
        "nickname": " Alice ",
        "city": " Berlin ",
        "language": "en",
        "intent": "open",
        "humour_tags": ["dry"]
    });
    let join_req = json!({
        "after": null,
        "adult": true,
        "consent_version": "1",
        "introductions": true,
        "profile": valid_profile
    })
    .to_string();
    let (s, _, body) = send_http(
        addr,
        Some(&alice_token),
        "POST",
        "/v1/matching/membership",
        &join_req,
    )
    .await;
    assert_eq!(s, 200);
    let joined = json_body(&body);
    assert_eq!(joined["outcome"], "joined");
    let first_id: Uuid = joined["membership"]["id"]
        .as_str()
        .unwrap()
        .parse()
        .unwrap();
    assert_eq!(joined["membership"]["profile"]["nickname"], "Alice");
    assert_eq!(joined["membership"]["consent_version"], "1");
    assert_eq!(joined["membership"]["generation"], 0);

    // An existing membership must not bypass validation of a new join request.
    let mut invalid_consent: Value = serde_json::from_str(&join_req).unwrap();
    invalid_consent["consent_version"] = json!("unsupported");
    let mut invalid_profile: Value = serde_json::from_str(&join_req).unwrap();
    invalid_profile["profile"]["nickname"] = json!("");
    for invalid in [invalid_consent, invalid_profile] {
        let (status, _, response) = send_http(
            addr,
            Some(&alice_token),
            "POST",
            "/v1/matching/membership",
            &invalid.to_string(),
        )
        .await;
        assert_eq!(status, 400);
        assert_eq!(json_body(&response)["code"], "invalid_request");
    }

    let (s, _, body) = send_http(addr, Some(&alice_token), "GET", "/v1/matching/status", "").await;
    assert_eq!(s, 200);
    assert_eq!(
        json_body(&body),
        json!({"available": true, "membership_id": first_id})
    );

    // 3. Profile / paused / introductions updates & stale 409.
    let (s, _, body) = send_http(
        addr,
        Some(&alice_token),
        "PUT",
        &format!("/v1/matching/membership/{first_id}/paused"),
        r#"{"generation":0,"paused":true}"#,
    )
    .await;
    assert_eq!(s, 200);
    assert_eq!(json_body(&body)["generation"], 1);
    assert_eq!(json_body(&body)["paused"], true);

    // Old generation with another value -> 409 stale.
    let (s, _, body) = send_http(
        addr,
        Some(&alice_token),
        "PUT",
        &format!("/v1/matching/membership/{first_id}/paused"),
        r#"{"generation":0,"paused":false}"#,
    )
    .await;
    assert_eq!(s, 409);
    assert_eq!(
        json_body(&body),
        json!({"code": "stale", "message": "stale"})
    );

    let (s, _, body) = send_http(
        addr,
        Some(&alice_token),
        "PUT",
        &format!("/v1/matching/membership/{first_id}/introductions"),
        r#"{"generation":1,"introductions":false}"#,
    )
    .await;
    assert_eq!(s, 200);
    assert_eq!(json_body(&body)["generation"], 2);

    let (s, _, body) = send_http(
        addr,
        Some(&alice_token),
        "PUT",
        &format!("/v1/matching/membership/{first_id}/profile"),
        &json!({
            "generation": 0,
            "profile": {
                "nickname": "Changed",
                "city": "Berlin",
                "language": "en",
                "intent": "open",
                "humour_tags": ["dry"]
            }
        })
        .to_string(),
    )
    .await;
    assert_eq!(s, 409);
    assert_eq!(json_body(&body)["code"], "stale");

    // 4. Cards pagination & answers upload/read & answered counter (likes + passes only).
    let (s, _, body) = send_http(
        addr,
        Some(&alice_token),
        "GET",
        &format!("/v1/matching/membership/{first_id}/cards?limit=1"),
        "",
    )
    .await;
    assert_eq!(s, 200);
    let page1 = json_body(&body);
    assert_eq!(page1["cards"].as_array().unwrap().len(), 1);
    assert_eq!(page1["cards"][0]["id"], card_1.to_string());
    assert_eq!(page1["cards"][0]["picture"], "ab".repeat(32));
    assert_eq!(page1["next_after"], 1);

    let (s, _, body) = send_http(
        addr,
        Some(&alice_token),
        "GET",
        &format!("/v1/matching/membership/{first_id}/cards?limit=2"),
        "",
    )
    .await;
    assert_eq!(s, 200);
    let exact_page = json_body(&body);
    assert_eq!(exact_page["cards"].as_array().unwrap().len(), 2);
    assert_eq!(exact_page["next_after"], Value::Null);

    let (s, _, body) = send_http(
        addr,
        Some(&alice_token),
        "GET",
        &format!("/v1/matching/membership/{first_id}/cards?after=1&limit=10"),
        "",
    )
    .await;
    assert_eq!(s, 200);
    let page2 = json_body(&body);
    assert_eq!(page2["cards"].as_array().unwrap().len(), 1);
    assert_eq!(page2["cards"][0]["id"], card_2.to_string());
    assert_eq!(page2["next_after"], Value::Null);

    let put_answers = json!({
        "answers": [
            {"card_id": card_2, "answer": "skip", "revision": 1},
            {"card_id": card_1, "answer": "like", "tone": "so_me", "revision": 1},
            {"card_id": card_3_withdrawn, "answer": "pass", "revision": 1}
        ]
    })
    .to_string();
    let (s, _, body) = send_http(
        addr,
        Some(&alice_token),
        "PUT",
        &format!("/v1/matching/membership/{first_id}/answers"),
        &put_answers,
    )
    .await;
    assert_eq!(s, 200);
    let saved_res = json_body(&body);
    assert_eq!(saved_res["results"][0]["status"], "saved");
    assert_eq!(saved_res["results"][1]["status"], "saved");
    assert_eq!(saved_res["results"][2]["status"], "gone");

    let (s, _, body) = send_http(
        addr,
        Some(&alice_token),
        "GET",
        "/v1/matching/membership",
        "",
    )
    .await;
    assert_eq!(s, 200);
    assert_eq!(json_body(&body)["answered"], 1); // 1 like + 0 pass (skip does not count)

    // Pass also counts; none (undo) decrements answered.
    let update_answers = json!({
        "answers": [
            {"card_id": card_2, "answer": "pass", "revision": 2},
            {"card_id": card_1, "answer": "none", "revision": 2}
        ]
    })
    .to_string();
    let (s, _, _) = send_http(
        addr,
        Some(&alice_token),
        "PUT",
        &format!("/v1/matching/membership/{first_id}/answers"),
        &update_answers,
    )
    .await;
    assert_eq!(s, 200);
    let (s, _, body) = send_http(
        addr,
        Some(&alice_token),
        "GET",
        "/v1/matching/membership",
        "",
    )
    .await;
    assert_eq!(s, 200);
    assert_eq!(json_body(&body)["answered"], 1); // 0 like + 1 pass (none does not count)

    let (s, _, body) = send_http(
        addr,
        Some(&alice_token),
        "GET",
        &format!("/v1/matching/membership/{first_id}/answers?limit=1"),
        "",
    )
    .await;
    assert_eq!(s, 200);
    let ans_p1 = json_body(&body);
    assert_eq!(ans_p1["answers"].as_array().unwrap().len(), 1);
    let next_card = ans_p1["next_after"].as_str().unwrap().to_owned();
    let (s, _, body) = send_http(
        addr,
        Some(&alice_token),
        "GET",
        &format!("/v1/matching/membership/{first_id}/answers?after={next_card}&limit=10"),
        "",
    )
    .await;
    assert_eq!(s, 200);
    let ans_p2 = json_body(&body);
    assert_eq!(ans_p2["answers"].as_array().unwrap().len(), 1);
    assert_eq!(ans_p2["next_after"], Value::Null);

    // 5. Leave, stale join over HTTP, then rejoin with after=first_id.
    let (s, _, _) = send_http(
        addr,
        Some(&alice_token),
        "DELETE",
        &format!("/v1/matching/membership/{first_id}"),
        "",
    )
    .await;
    assert_eq!(s, 204);
    let (s, _, _) = send_http(
        addr,
        Some(&alice_token),
        "DELETE",
        &format!("/v1/matching/membership/{first_id}"),
        "",
    )
    .await;
    assert_eq!(s, 204);

    let (s, _, body) = send_http(
        addr,
        Some(&alice_token),
        "POST",
        "/v1/matching/membership",
        &join_req,
    )
    .await;
    assert_eq!(s, 200);
    assert_eq!(
        json_body(&body),
        json!({"outcome": "stale", "membership": null, "newest": first_id})
    );

    let rejoin_req = json!({
        "after": first_id,
        "adult": true,
        "consent_version": "1",
        "introductions": false,
        "profile": valid_profile
    })
    .to_string();
    let (s, _, body) = send_http(
        addr,
        Some(&alice_token),
        "POST",
        "/v1/matching/membership",
        &rejoin_req,
    )
    .await;
    assert_eq!(s, 200);
    assert_eq!(json_body(&body)["outcome"], "joined");
    let second_id: Uuid = json_body(&body)["membership"]["id"]
        .as_str()
        .unwrap()
        .parse()
        .unwrap();
    assert_ne!(second_id, first_id);

    // 6. Refused join over HTTP (adult: false with profile: null, then adult: true still refused).
    let refuse_req = json!({
        "after": null,
        "adult": false,
        "consent_version": "1",
        "introductions": false,
        "profile": null
    })
    .to_string();
    let (s, _, body) = send_http(
        addr,
        Some(&bob_token),
        "POST",
        "/v1/matching/membership",
        &refuse_req,
    )
    .await;
    assert_eq!(s, 200);
    assert_eq!(
        json_body(&body),
        json!({"outcome": "refused", "membership": null, "newest": null})
    );
    let (s, _, body) = send_http(
        addr,
        Some(&bob_token),
        "POST",
        "/v1/matching/membership",
        &join_req,
    )
    .await;
    assert_eq!(s, 200);
    assert_eq!(json_body(&body)["outcome"], "refused");
    let (s, _, body) =
        send_http(addr, Some(&bob_token), "GET", "/v1/matching/membership", "").await;
    assert_eq!(s, 200);
    assert_eq!(json_body(&body)["refused"], true);

    // 7. Delisted person (charlie) learns membership_id from status and leaves.
    let (s, _, body) = send_http(
        addr,
        Some(&charlie_token),
        "POST",
        "/v1/matching/membership",
        &join_req,
    )
    .await;
    assert_eq!(s, 200);
    let charlie_id: Uuid = json_body(&body)["membership"]["id"]
        .as_str()
        .unwrap()
        .parse()
        .unwrap();
    let (delist_addr, delist_task) = spawn_server(String::new(), String::new()).await;

    let (s, _, body) = send_http(
        delist_addr,
        Some(&charlie_token),
        "GET",
        "/v1/matching/status",
        "",
    )
    .await;
    assert_eq!(s, 200);
    let status_json = json_body(&body);
    assert_eq!(status_json["available"], false);
    let learned_id = status_json["membership_id"].as_str().unwrap();
    assert_eq!(learned_id, charlie_id.to_string());

    let (s, _, _) = send_http(
        delist_addr,
        Some(&charlie_token),
        "DELETE",
        &format!("/v1/matching/membership/{learned_id}"),
        "",
    )
    .await;
    assert_eq!(s, 204);
    let (s, _, body) = send_http(
        delist_addr,
        Some(&charlie_token),
        "GET",
        "/v1/matching/status",
        "",
    )
    .await;
    assert_eq!(s, 200);
    assert_eq!(json_body(&body), json!({"available": false}));

    // 8. Bad input (including unknown wire enums and >32KB bodies) never appears in answer.
    let secret = "SUPER_SECRET_SENTINEL_987654";
    let bad_requests: Vec<(&str, String, String)> =
        vec![
        ("POST", "/v1/matching/membership".into(), format!("{{\"bad\":\"{secret}\"")),
        (
            "POST",
            "/v1/matching/membership".into(),
            json!({
                "after": null,
                "adult": true,
                "consent_version": "1",
                "introductions": true,
                "profile": null
            })
            .to_string(),
        ),
        (
            "POST",
            "/v1/matching/membership".into(),
            json!({
                "adult": true,
                "consent_version": "1",
                "introductions": true,
                "profile": valid_profile
            })
            .to_string(),
        ),
        (
            "POST",
            "/v1/matching/membership".into(),
            json!({
                "after": null,
                "adult": true,
                "consent_version": "1",
                "introductions": true
            })
            .to_string(),
        ),
        (
            "PUT",
            format!("/v1/matching/membership/{second_id}/profile"),
            json!({
                "generation": 0,
                "profile": {
                    "nickname": secret,
                    "city": "Berlin",
                    "language": "en",
                    "intent": secret,
                    "humour_tags": [secret]
                }
            })
            .to_string(),
        ),
        (
            "PUT",
            format!("/v1/matching/membership/{second_id}/profile"),
            json!({
                "generation": 0,
                "profile": {
                    "nickname": format!("{secret}\n"),
                    "city": "Berlin",
                    "language": "en",
                    "intent": "open",
                    "humour_tags": []
                }
            })
            .to_string(),
        ),
        (
            "PUT",
            format!("/v1/matching/membership/{second_id}/answers"),
            json!({
                "answers": [{"card_id": card_1, "answer": secret, "revision": 1}]
            })
            .to_string(),
        ),
        (
            "PUT",
            format!("/v1/matching/membership/{second_id}/answers"),
            json!({
                "answers": [{"card_id": card_1, "answer": "like", "tone": secret, "revision": 1}]
            })
            .to_string(),
        ),
        (
            "PUT",
            format!("/v1/matching/membership/{secret}/paused"),
            r#"{"generation":0,"paused":true}"#.into(),
        ),
        (
            "GET",
            format!("/v1/matching/membership/{second_id}/cards?after={secret}"),
            String::new(),
        ),
        (
            "GET",
            format!("/v1/matching/membership/{second_id}/cards?after=-1"),
            String::new(),
        ),
        (
            "GET",
            format!("/v1/matching/membership/{second_id}/cards?limit=51"),
            String::new(),
        ),
        (
            "GET",
            format!("/v1/matching/membership/{second_id}/answers?after={secret}"),
            String::new(),
        ),
        (
            "PUT",
            format!("/v1/matching/membership/{second_id}/profile"),
            format!("{{\"padding\":\"{}\"}}", "x".repeat(32 * 1024 + 64)),
        ),
    ];
    for (method, path, body) in bad_requests {
        let (s, _, resp) = send_http(addr, Some(&alice_token), method, &path, &body).await;
        assert_eq!(s, 400, "{method} {path}: {resp}");
        assert_eq!(
            json_body(&resp),
            json!({"code": "invalid_request", "message": "invalid request"})
        );
        assert!(!resp.contains(secret));
    }

    // Bad consent version when joining without an open membership -> 400 without echoing input.
    let (s, _, _) = send_http(
        addr,
        Some(&alice_token),
        "DELETE",
        &format!("/v1/matching/membership/{second_id}"),
        "",
    )
    .await;
    assert_eq!(s, 204);
    let bad_consent_req = json!({
        "after": second_id,
        "adult": true,
        "consent_version": secret,
        "introductions": true,
        "profile": valid_profile
    })
    .to_string();
    let (s, _, resp) = send_http(
        addr,
        Some(&alice_token),
        "POST",
        "/v1/matching/membership",
        &bad_consent_req,
    )
    .await;
    assert_eq!(s, 400, "bad consent_version: {resp}");
    assert_eq!(
        json_body(&resp),
        json!({"code": "invalid_request", "message": "invalid request"})
    );
    assert!(!resp.contains(secret));

    cancel.cancel();
    server_task.await.unwrap().unwrap();
    delist_task.await.unwrap().unwrap();
    matching_pool.close().await;
    pool.close().await;
}

#[tokio::test]
async fn taste_http_rate_limits_enforce_per_account_windows() {
    let container = Postgres::default()
        .with_tag("17-alpine")
        .start()
        .await
        .unwrap();
    let db_url = format!(
        "postgres://postgres:postgres@{}:{}/postgres",
        container.get_host().await.unwrap(),
        container.get_host_port_ipv4(5432).await.unwrap()
    );
    let db_config =
        DatabaseConfig::from_env(|k| (k == "RELAY_DATABASE_URL").then(|| db_url.clone())).unwrap();
    let pool = postgres::connect_pool(&db_config).await.unwrap();
    postgres::run_migrations(&pool).await.unwrap();
    let matching_pool = postgres::connect_matching_pool(&db_config).await.unwrap();

    let alice = insert_user(&pool, "rate_alice").await;
    let bob = insert_user(&pool, "rate_bob").await;

    let pair = AsymmetricKeyPair::<V4>::generate().unwrap();
    let keys = TokenKeyring::new(
        "taste-limits".into(),
        vec![("taste-limits".into(), pair.secret.clone())],
    )
    .unwrap();
    let auth_keys = TokenKeyring::new(
        "taste-limits".into(),
        vec![("taste-limits".into(), pair.secret)],
    )
    .unwrap();
    let (alice_token, _) = issue_token(&pool, &keys, alice).await;
    let (bob_token, _) = issue_token(&pool, &keys, bob).await;

    let taste = Arc::new(TasteService::new(
        PgUnitOfWork::new(matching_pool.clone()),
        PgTasteRepository,
        PgConversationRepository,
        UserService::new(PgUserRepository::new(matching_pool.clone())),
        UuidV7Generator,
    ));
    let auth = Arc::new(AuthService::new(
        PgAuthPorts::new(
            pool.clone(),
            UnusedEmail,
            RegistryKicker::new(ConnectionRegistry::default()),
        ),
        PasswordHasherPool::new(2),
        auth_keys,
        "http://127.0.0.1".into(),
    ));

    let start = Instant::now();
    let clock = Arc::new(AtomicU64::new(0));
    let read_clock = Arc::clone(&clock);
    let limits =
        HttpRateLimits::with_clock(LOGIN_RATE, REGISTRATION_RATE, WS_CONNECT_RATE, move || {
            start + Duration::from_secs(read_clock.load(Ordering::SeqCst))
        });
    let mut state = AppState::new(auth)
        .with_rate_limits(limits)
        .with_taste(taste.clone());
    state.matching = MatchingAccess::from_env(|k| match k {
        "RELAY_MATCHING" => Some("true".into()),
        "RELAY_MATCHING_OWN_ACCOUNTS" => Some(format!("{},{}", alice.0, bob.0)),
        _ => None,
    })
    .unwrap();
    let router = http::apply_matching_gate(
        http::router(state.clone()).merge(http::taste_router(state.clone(), Arc::clone(&taste))),
        state,
    );
    let cancel = CancellationToken::new();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let task = tokio::spawn(http::serve(listener, router, cancel.clone()));

    let missing_id = Uuid::now_v7();
    let assert_429 = |status: u16, head: &str, body: &str| {
        assert_eq!(status, 429, "{body}");
        assert!(head.to_ascii_lowercase().contains("retry-after:"));
        assert_eq!(json_body(body)["code"], "rate_limited");
    };

    let valid_join = r#"{"after":null,"adult":true,"consent_version":"1","introductions":false,"profile":{"nickname":"a","city":"b","language":"en","intent":"open","humour_tags":[]}}"#;
    let (status, _, joined) = send_http(
        addr,
        Some(&alice_token),
        "POST",
        "/v1/matching/membership",
        valid_join,
    )
    .await;
    assert_eq!(status, 200);
    let membership = json_body(&joined)["membership"]["id"]
        .as_str()
        .unwrap()
        .to_owned();

    // Reads: 120 / minute
    for _ in 0..120 {
        let (s, _, _) = send_http(
            addr,
            Some(&alice_token),
            "GET",
            "/v1/matching/membership",
            "",
        )
        .await;
        assert_eq!(s, 200);
    }
    let (s, head, body) = send_http(
        addr,
        Some(&alice_token),
        "GET",
        &format!("/v1/matching/membership/{missing_id}/cards"),
        "",
    )
    .await;
    assert_429(s, &head, &body);
    let (s, _, _) = send_http(addr, Some(&bob_token), "GET", "/v1/matching/membership", "").await;
    assert_eq!(s, 200);

    // Changes: 30 / minute
    for _ in 0..30 {
        let (s, _, _) = send_http(
            addr,
            Some(&alice_token),
            "PUT",
            &format!("/v1/matching/membership/{missing_id}/paused"),
            r#"{"generation":0,"paused":true}"#,
        )
        .await;
        assert_eq!(s, 404);
    }
    let (s, head, body) = send_http(
        addr,
        Some(&alice_token),
        "PUT",
        &format!("/v1/matching/membership/{missing_id}/paused"),
        r#"{"generation":0,"paused":true}"#,
    )
    .await;
    assert_429(s, &head, &body);

    // Answers: 60 / minute
    for _ in 0..60 {
        let (s, _, _) = send_http(
            addr,
            Some(&alice_token),
            "PUT",
            &format!("/v1/matching/membership/{missing_id}/answers"),
            r#"{"answers":[]}"#,
        )
        .await;
        assert_eq!(s, 404);
    }
    let (s, head, body) = send_http(
        addr,
        Some(&alice_token),
        "PUT",
        &format!("/v1/matching/membership/{missing_id}/answers"),
        r#"{"answers":[]}"#,
    )
    .await;
    assert_429(s, &head, &body);

    // Joining: 10 / hour
    let bad_join = r#"{"after":null,"adult":true,"consent_version":"bad","introductions":false,"profile":{"nickname":"a","city":"b","language":"en","intent":"open","humour_tags":[]}}"#;
    for _ in 0..9 {
        let (s, _, _) = send_http(
            addr,
            Some(&alice_token),
            "POST",
            "/v1/matching/membership",
            bad_join,
        )
        .await;
        assert_eq!(s, 400);
    }
    let (s, head, body) = send_http(
        addr,
        Some(&alice_token),
        "POST",
        "/v1/matching/membership",
        bad_join,
    )
    .await;
    assert_429(s, &head, &body);

    // Exhausted change and join budgets cannot block leaving; leave has its own budget.
    let leave_path = format!("/v1/matching/membership/{membership}");
    for _ in 0..30 {
        let (status, _, _) = send_http(addr, Some(&alice_token), "DELETE", &leave_path, "").await;
        assert_eq!(status, 204);
    }
    let (status, head, body) = send_http(addr, Some(&alice_token), "DELETE", &leave_path, "").await;
    assert_429(status, &head, &body);
    let (status, _, _) = send_http(addr, Some(&bob_token), "DELETE", &leave_path, "").await;
    assert_eq!(status, 404);

    // After 60 seconds reads/changes/answers refill, while joining (1 hour) stays limited.
    clock.store(60, Ordering::SeqCst);
    let (status, _, _) = send_http(addr, Some(&alice_token), "DELETE", &leave_path, "").await;
    assert_eq!(status, 204);
    let (s, _, _) = send_http(
        addr,
        Some(&alice_token),
        "GET",
        "/v1/matching/membership",
        "",
    )
    .await;
    assert_eq!(s, 200);
    let (s, head, body) = send_http(
        addr,
        Some(&alice_token),
        "POST",
        "/v1/matching/membership",
        bad_join,
    )
    .await;
    assert_429(s, &head, &body);

    clock.store(3_600, Ordering::SeqCst);
    let (s, _, _) = send_http(
        addr,
        Some(&alice_token),
        "POST",
        "/v1/matching/membership",
        bad_join,
    )
    .await;
    assert_eq!(s, 400);

    cancel.cancel();
    task.await.unwrap().unwrap();
    matching_pool.close().await;
    pool.close().await;
}
