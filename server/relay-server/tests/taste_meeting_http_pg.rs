#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Pictures, introductions, replies and reports over HTTP, and the clean-up job
//! (`ADR-064`, `ADR-065`, `ADR-066`, `ADR-069`; `TST-018`, `TST-020`).

mod common;
#[path = "common/taste_meeting.rs"]
mod taste_meeting;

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
use relay_domain::{DeviceId, SessionId, SystemClock, UserId, UuidV7Generator};
use relay_server::{
    config::{DatabaseConfig, MatchingAccess},
    infrastructure::postgres::{
        self, PgUnitOfWork, conversations::PgConversationRepository,
        messaging::PgMessageRepository, outbox::PgOutboxWriter, ports::PgAuthPorts,
        sync::PgSyncRepository, taste::PgTasteRepository, users::PgUserRepository,
    },
    modules::{
        auth::{
            ACCESS_TOKEN_LIFETIME, AccessClaims, AuthService, PasswordHasherPool, TokenKeyring,
            email::{EmailError, EmailSender, OutgoingEmail},
            hash_token,
        },
        conversations::{ConversationHttpService, ConversationsService},
        sync::SyncService,
        taste::{PictureService, ReportAdmin, TastePruner, TasteRemoval, TasteService},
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
use taste_meeting::{card, introduce, member};
use testcontainers_modules::{
    postgres::Postgres,
    testcontainers::{ContainerAsync, ImageExt, runners::AsyncRunner},
};
use time::{OffsetDateTime, format_description::well_known::Rfc3339};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    time::Instant,
};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

const STATUS: &str = "/v1/matching/status";
const INTRODUCTION: &str = "/v1/matching/introduction";
const INTERESTED: &str = r#"{"reply":"interested"}"#;
const NOT_NOW: &str = r#"{"reply":"not_now"}"#;
const SPAM: &str = r#"{"reason":"spam"}"#;

struct UnusedEmail;
impl EmailSender for UnusedEmail {
    async fn send(&self, _: OutgoingEmail) -> Result<(), EmailError> {
        Err(EmailError::Delivery)
    }
}

type Auth = AuthService<PgAuthPorts<UnusedEmail, RegistryKicker>>;

struct World {
    _container: ContainerAsync<Postgres>,
    pool: PgPool,
    matching_pool: PgPool,
    keys: TokenKeyring,
    auth: Arc<Auth>,
    limits: HttpRateLimits,
    clock: Arc<AtomicU64>,
    stop: CancellationToken,
}

impl World {
    async fn start() -> Self {
        let container = Postgres::default()
            .with_tag("17-alpine")
            .start()
            .await
            .unwrap();
        let url = format!(
            "postgres://postgres:postgres@{}:{}/postgres",
            container.get_host().await.unwrap(),
            container.get_host_port_ipv4(5432).await.unwrap()
        );
        let config =
            DatabaseConfig::from_env(|k| (k == "RELAY_DATABASE_URL").then(|| url.clone())).unwrap();
        let pool = postgres::connect_pool(&config).await.unwrap();
        postgres::run_migrations(&pool).await.unwrap();
        let matching_pool = postgres::connect_matching_pool(&config).await.unwrap();

        let pair = AsymmetricKeyPair::<V4>::generate().unwrap();
        let ring = || {
            TokenKeyring::new(
                "taste-meeting".into(),
                vec![("taste-meeting".into(), pair.secret.clone())],
            )
            .unwrap()
        };
        let auth = Arc::new(AuthService::new(
            PgAuthPorts::new(
                pool.clone(),
                UnusedEmail,
                RegistryKicker::new(ConnectionRegistry::default()),
            ),
            PasswordHasherPool::new(2),
            ring(),
            "http://127.0.0.1".into(),
        ));
        let start = Instant::now();
        let clock = Arc::new(AtomicU64::new(0));
        let read_clock = Arc::clone(&clock);
        let limits =
            HttpRateLimits::with_clock(LOGIN_RATE, REGISTRATION_RATE, WS_CONNECT_RATE, move || {
                start + Duration::from_secs(read_clock.load(Ordering::SeqCst))
            });
        Self {
            _container: container,
            pool,
            matching_pool,
            keys: ring(),
            auth,
            limits,
            clock,
            stop: CancellationToken::new(),
        }
    }

    async fn person(&self, handle: &str) -> (UserId, String) {
        let user = UserId(Uuid::now_v7());
        sqlx::query(
            "INSERT INTO users (id, handle, email, password_hash, email_verified_at)
             VALUES ($1, $2, $3, 'hash', now())",
        )
        .bind(user.0)
        .bind(handle)
        .bind(format!("{handle}@example.com"))
        .execute(&self.pool)
        .await
        .unwrap();
        let device = DeviceId(Uuid::now_v7());
        sqlx::query("INSERT INTO devices (id, user_id, platform) VALUES ($1, $2, 'ios')")
            .bind(device.0)
            .bind(user.0)
            .execute(&self.pool)
            .await
            .unwrap();
        let session = SessionId(Uuid::now_v7());
        let now = OffsetDateTime::now_utc();
        sqlx::query(
            "INSERT INTO sessions (id, device_id, family_id, refresh_token_hash, expires_at)
             VALUES ($1, $2, $3, $4, $5)",
        )
        .bind(session.0)
        .bind(device.0)
        .bind(Uuid::now_v7())
        .bind(hash_token(&session.to_string()).as_slice())
        .bind(now + time::Duration::days(1))
        .execute(&self.pool)
        .await
        .unwrap();
        let token = self
            .keys
            .issue(&AccessClaims {
                user_id: user,
                device_id: device,
                session_id: session,
                issued_at: now,
                expires_at: now + ACCESS_TOKEN_LIFETIME,
            })
            .unwrap();
        (user, token)
    }

    /// All routes composed as in production: reads on the matching pool, writes on the other one.
    async fn serve(&self, enabled: bool, listed: &[UserId]) -> SocketAddr {
        let own = listed
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join(",");
        let access = MatchingAccess::from_env(|key| match key {
            "RELAY_MATCHING" => Some(enabled.to_string()),
            "RELAY_MATCHING_OWN_ACCOUNTS" => Some(own.clone()),
            _ => None,
        })
        .unwrap();
        let taste = Arc::new(TasteService::new(
            PgUnitOfWork::new(self.matching_pool.clone()),
            PgTasteRepository,
            PgConversationRepository,
            UserService::new(PgUserRepository::new(self.matching_pool.clone())),
            UuidV7Generator,
        ));
        let reads = taste_meeting::introductions(&self.matching_pool, access.clone());
        let mut state = AppState::new(Arc::clone(&self.auth))
            .with_rate_limits(self.limits.clone())
            .with_taste(taste.clone())
            .with_introductions(reads.clone());
        state.matching = access.clone();
        let uow = PgUnitOfWork::new(self.pool.clone());
        let conversations = Arc::new(ConversationHttpService::new(
            ConversationsService::new(uow.clone(), PgConversationRepository, UuidV7Generator),
            UserService::new(PgUserRepository::new(self.pool.clone())),
            SyncService::new(uow, PgSyncRepository),
            PgOutboxWriter,
            PgMessageRepository,
        ));
        let pictures = Arc::new(PictureService::new(
            PgUnitOfWork::new(self.matching_pool.clone()),
            PgTasteRepository,
        ));
        let routes = http::router_with_conversations(state.clone(), conversations)
            .merge(http::taste_router(state.clone(), taste))
            .merge(http::picture_router(state.clone(), pictures))
            .merge(http::meeting_router(
                state.clone(),
                reads,
                taste_meeting::introductions(&self.pool, access),
                taste_meeting::reports(&self.pool),
            ));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        tokio::spawn(http::serve(
            listener,
            http::apply_matching_gate(routes, state),
            self.stop.clone(),
        ));
        address
    }

    async fn count(&self, sql: &'static str) -> i64 {
        sqlx::query_scalar(sql).fetch_one(&self.pool).await.unwrap()
    }
}

impl Drop for World {
    fn drop(&mut self) {
        self.stop.cancel();
    }
}

struct Answer {
    status: u16,
    head: String,
    body: Vec<u8>,
}

impl Answer {
    fn json(&self) -> Value {
        serde_json::from_slice(&self.body).unwrap()
    }

    /// Only the fixed error of the catalogue, never anything about the reason or the input.
    fn assert_error(&self, status: u16, code: &str, context: &str) {
        assert_eq!(self.status, status, "{context}");
        let body = self.json();
        assert_eq!(body["code"], code, "{context}");
        assert_eq!(body.as_object().unwrap().len(), 2, "{context}");
    }

    fn header(&self, name: &str) -> Option<&str> {
        self.head.lines().skip(1).find_map(|line| {
            let (key, value) = line.split_once(':')?;
            key.eq_ignore_ascii_case(name).then(|| value.trim())
        })
    }
}

async fn send(
    address: SocketAddr,
    token: Option<&str>,
    method: &str,
    path: &str,
    body: &str,
) -> Answer {
    let auth = token
        .map(|token| format!("Authorization: Bearer {token}\r\n"))
        .unwrap_or_default();
    let wire = format!(
        "{method} {path} HTTP/1.1\r\nHost: localhost\r\n{auth}Content-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    tokio::time::timeout(Duration::from_secs(10), async {
        let mut stream = tokio::net::TcpStream::connect(address).await.unwrap();
        stream.write_all(wire.as_bytes()).await.unwrap();
        let mut response = Vec::new();
        stream.read_to_end(&mut response).await.unwrap();
        let end = response
            .windows(4)
            .position(|window| window == b"\r\n\r\n")
            .unwrap();
        let head = String::from_utf8(response[..end].to_vec()).unwrap();
        Answer {
            status: head.split_whitespace().nth(1).unwrap().parse().unwrap(),
            head,
            body: response[end + 4..].to_vec(),
        }
    })
    .await
    .unwrap()
}

fn picture_path(byte: u8) -> String {
    format!("/v1/matching/pictures/{}", format!("{byte:02x}").repeat(32))
}

fn reply_path(id: Uuid) -> String {
    format!("/v1/matching/introductions/{id}/reply")
}

fn report_path(id: Uuid) -> String {
    format!("/v1/matching/introductions/{id}/report")
}

#[tokio::test]
async fn two_people_meet_over_http_up_to_an_ordinary_chat_in_both_lists() {
    let world = World::start().await;
    let (alice, alice_token) = world.person("meet_alice").await;
    let (bob, bob_token) = world.person("meet_bob").await;
    let address = world.serve(true, &[alice, bob]).await;
    let get = async |token: &str, path: &str| {
        let answer = send(address, Some(token), "GET", path, "").await;
        assert_eq!(answer.status, 200, "{path}");
        answer.json()
    };
    let reply = async |token: &str, id: Uuid, body: &str| {
        let answer = send(address, Some(token), "PUT", &reply_path(id), body).await;
        assert_eq!(answer.status, 200);
        answer.json()
    };

    let alice_member = member(&world.pool, alice, "Alice").await;
    let bob_member = member(&world.pool, bob, "Bob").await;
    assert_eq!(
        get(&alice_token, INTRODUCTION).await,
        json!({"introduction": null, "reason": "not_enough_answers"})
    );
    assert_eq!(
        get(&alice_token, STATUS).await,
        json!({"available": true, "membership_id": alice_member.id})
    );

    let mut cards = Vec::new();
    for position in 1..=3_u8 {
        cards.push(
            card(
                &world.pool,
                position.into(),
                position,
                "image/webp",
                b"picture",
                false,
            )
            .await,
        );
    }
    let introduction = introduce(&world.pool, 1, [alice_member, bob_member], &cards).await;
    let shared: Vec<Value> = (1..=3_u8)
        .zip(&cards)
        .map(|(position, id)| {
            json!({"id": id, "position": position, "description": "card",
                "picture": format!("{position:02x}").repeat(32)})
        })
        .collect();
    let first = get(&alice_token, INTRODUCTION).await;
    let closes_at = first["introduction"]["closes_at"].as_str().unwrap();
    assert!(OffsetDateTime::parse(closes_at, &Rfc3339).unwrap() > OffsetDateTime::now_utc());
    assert_eq!(
        first,
        json!({"introduction": {"id": introduction, "nickname": "Bob", "shared": shared,
            "closes_at": closes_at, "reply": null}, "reason": null})
    );
    for (token, member) in [(&alice_token, alice_member), (&bob_token, bob_member)] {
        assert_eq!(
            get(token, STATUS).await,
            json!({"available": true, "membership_id": member.id,
                "introduction_id": introduction})
        );
        assert_eq!(
            get(token, "/v1/conversations").await["conversations"],
            json!([])
        );
    }

    // An answer can be changed, and the other person never learns about it before the match.
    let no_match = json!({"matched": false, "conversation_id": null});
    assert_eq!(reply(&bob_token, introduction, NOT_NOW).await, no_match);
    assert_eq!(
        get(&bob_token, INTRODUCTION).await["introduction"]["reply"],
        "not_now"
    );
    assert_eq!(reply(&bob_token, introduction, INTERESTED).await, no_match);
    assert_eq!(get(&alice_token, INTRODUCTION).await, first);

    let matched = reply(&alice_token, introduction, INTERESTED).await;
    assert_eq!(matched["matched"], true);
    let chat: Uuid = matched["conversation_id"]
        .as_str()
        .unwrap()
        .parse()
        .unwrap();
    assert_eq!(reply(&alice_token, introduction, INTERESTED).await, matched);
    assert_eq!(reply(&bob_token, introduction, NOT_NOW).await, matched);
    for (token, nickname, peer) in [(&alice_token, "Bob", bob), (&bob_token, "Alice", alice)] {
        assert_eq!(
            get(token, INTRODUCTION).await,
            json!({"introduction": {"id": introduction, "nickname": nickname, "shared": shared,
                "closes_at": closes_at, "reply": "interested", "conversation_id": chat},
                "reason": null})
        );
        let list = get(token, "/v1/conversations").await;
        let list = list["conversations"].as_array().unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0]["id"], json!(chat));
        assert_eq!(list[0]["kind"], "direct");
        assert_eq!(list[0]["peer"]["user_id"], json!(peer));
        let single = get(token, &format!("/v1/conversations/{chat}")).await;
        assert_eq!(single["conversation"]["id"], json!(chat));
    }
}

#[tokio::test]
async fn every_caller_gets_the_right_answer_on_every_route() {
    let world = World::start().await;
    let (listed, listed_token) = world.person("listed").await;
    let (peer, peer_token) = world.person("peer").await;
    let (removed, removed_token) = world.person("removed").await;
    let (_, unlisted_token) = world.person("unlisted").await;
    let (newcomer, newcomer_token) = world.person("newcomer").await;
    let (stranger, stranger_token) = world.person("stranger").await;
    let (deleted, deleted_token) = world.person("deleted").await;
    let shared = card(&world.pool, 1, 7, "image/webp", b"picture", false).await;
    let listed_member = member(&world.pool, listed, "Listed").await;
    let peer_member = member(&world.pool, peer, "Peer").await;
    let removed_member = member(&world.pool, removed, "Removed").await;
    let deleted_member = member(&world.pool, deleted, "Deleted").await;
    member(&world.pool, stranger, "Stranger").await;
    let own = introduce(&world.pool, 1, [listed_member, peer_member], &[shared]).await;
    let theirs = introduce(&world.pool, 2, [removed_member, deleted_member], &[shared]).await;
    common::delete_user(&world.pool, deleted).await.unwrap();
    let list = [listed, peer, newcomer, stranger, deleted];
    let on = world.serve(true, &list).await;
    let off = world.serve(false, &list).await;

    let rows = async |address, token: Option<&str>, id: Uuid, expected: [(u16, &str); 4]| {
        for ((method, path, body), (status, code)) in [
            ("GET", picture_path(7), ""),
            ("GET", INTRODUCTION.to_owned(), ""),
            ("PUT", reply_path(id), NOT_NOW),
            ("POST", report_path(id), SPAM),
        ]
        .into_iter()
        .zip(expected)
        {
            let answer = send(address, token, method, &path, body).await;
            if status >= 400 {
                answer.assert_error(status, code, &format!("{method} {path}"));
            } else {
                assert_eq!(answer.status, status, "{method} {path}");
            }
            if status == 204 {
                assert!(answer.body.is_empty());
            }
        }
    };
    let unauthorized = [(401, "unauthorized"); 4];
    let unavailable = [(403, "matching_unavailable"); 4];
    let mut only_report = unavailable;

    rows(on, None, own, unauthorized).await;
    rows(on, Some("not-a-token"), own, unauthorized).await;
    rows(on, Some(&deleted_token), theirs, unauthorized).await;
    rows(off, None, own, unauthorized).await;
    rows(off, Some(&listed_token), own, unavailable).await;
    rows(off, Some(&removed_token), theirs, unavailable).await;
    only_report[3] = (404, "not_found");
    rows(on, Some(&unlisted_token), own, only_report).await;

    // Listed without a membership, and with one: a foreign introduction says nothing.
    let not_found = (404, "not_found");
    rows(
        on,
        Some(&newcomer_token),
        own,
        [(200, ""), not_found, not_found, not_found],
    )
    .await;
    rows(
        on,
        Some(&stranger_token),
        own,
        [(200, ""), (200, ""), not_found, not_found],
    )
    .await;
    for (method, path, body) in [
        ("PUT", [own, Uuid::now_v7()].map(reply_path), INTERESTED),
        ("POST", [own, Uuid::now_v7()].map(report_path), SPAM),
    ] {
        let foreign = send(on, Some(&stranger_token), method, &path[0], body).await;
        let unknown = send(on, Some(&stranger_token), method, &path[1], body).await;
        assert_eq!((foreign.status, unknown.status), (404, 404));
        assert_eq!(foreign.body, unknown.body);
    }
    assert_eq!(world.count("SELECT count(*) FROM taste_reports").await, 0);
    assert_eq!(world.count("SELECT count(*) FROM contact_stops").await, 0);
    assert_eq!(
        world
            .count("SELECT count(*) FROM taste_introduction_sides WHERE reply IS NOT NULL")
            .await,
        0
    );

    // Taken off the list: status names the introduction, and it can be reported. Nothing else.
    let status = send(on, Some(&removed_token), "GET", STATUS, "").await;
    assert_eq!(
        status.json(),
        json!({"available": false, "membership_id": removed_member.id,
            "introduction_id": theirs})
    );
    let status = send(off, Some(&removed_token), "GET", STATUS, "").await;
    assert_eq!(status.json(), json!({"available": false}));
    only_report[3] = (204, "");
    rows(on, Some(&removed_token), theirs, only_report).await;
    rows(on, Some(&removed_token), theirs, only_report).await;
    assert_eq!(world.count("SELECT count(*) FROM taste_reports").await, 1);
    // The other account is gone, so there is nobody to block.
    assert_eq!(world.count("SELECT count(*) FROM contact_stops").await, 0);

    // A report blocks; the reported person sees no difference and just gets no match.
    let before = send(on, Some(&peer_token), "GET", INTRODUCTION, "").await;
    rows(
        on,
        Some(&listed_token),
        own,
        [(200, ""), (200, ""), (200, ""), (204, "")],
    )
    .await;
    assert_eq!(world.count("SELECT count(*) FROM contact_stops").await, 1);
    let after = send(on, Some(&peer_token), "GET", INTRODUCTION, "").await;
    assert_eq!(before.json(), after.json());
    for token in [&peer_token, &listed_token] {
        let answer = send(on, Some(token), "PUT", &reply_path(own), INTERESTED).await;
        assert_eq!(answer.status, 200);
        assert_eq!(
            answer.json(),
            json!({"matched": false, "conversation_id": null})
        );
    }
    assert_eq!(world.count("SELECT count(*) FROM conversations").await, 0);

    // Closed: the same answer as for an unknown introduction, and no introduction in status.
    sqlx::query(
        "UPDATE taste_introductions
         SET created_at = now() - interval '145 hours', closes_at = now() - interval '1 hour'",
    )
    .execute(&world.pool)
    .await
    .unwrap();
    send(on, Some(&peer_token), "PUT", &reply_path(own), INTERESTED)
        .await
        .assert_error(404, "not_found", "closed introduction");
    assert_eq!(
        send(on, Some(&peer_token), "GET", INTRODUCTION, "")
            .await
            .json(),
        json!({"introduction": null, "reason": "not_enough_answers"})
    );
    assert_eq!(
        send(on, Some(&peer_token), "GET", STATUS, "").await.json(),
        json!({"available": true, "membership_id": peer_member.id})
    );
}

#[tokio::test]
async fn pictures_have_their_headers_and_bad_input_never_comes_back() {
    let world = World::start().await;
    let (user, token) = world.person("pictures").await;
    let address = world.serve(true, &[user]).await;
    // Not UTF-8, so that a conversion to text on the way would show.
    let bytes = [0xff_u8, 0xd8, 0x00, b'\r', b'\n', 0xfe];
    card(&world.pool, 1, 0xa1, "image/webp", &bytes, false).await;
    card(&world.pool, 2, 0xa2, "image/jpeg", &bytes, false).await;
    card(&world.pool, 3, 0xa3, "image/webp", &bytes, true).await;
    for (hash, media_type) in [(0xa1, "image/webp"), (0xa2, "image/jpeg")] {
        let answer = send(address, Some(&token), "GET", &picture_path(hash), "").await;
        assert_eq!(answer.status, 200);
        assert_eq!(answer.body, bytes);
        assert_eq!(answer.header("content-type"), Some(media_type));
        assert_eq!(
            answer.header("cache-control"),
            Some("private, max-age=31536000, immutable")
        );
    }
    // The picture of a withdrawn card and an unknown one look the same and are never cached.
    for hash in [0xa3, 0xa4] {
        let answer = send(address, Some(&token), "GET", &picture_path(hash), "").await;
        answer.assert_error(404, "not_found", "picture");
        assert_eq!(answer.header("cache-control"), None);
    }

    let secret = "secret-sentinel-4711";
    let id = Uuid::now_v7();
    let long = format!("{{\"reply\":\"{}\"}}", "x".repeat(32 * 1024));
    for (method, path, body) in [
        (
            "GET",
            format!("/v1/matching/pictures/{secret}"),
            String::new(),
        ),
        (
            "GET",
            format!("/v1/matching/pictures/{}", "A1".repeat(32)),
            String::new(),
        ),
        (
            "GET",
            format!("/v1/matching/pictures/{}", "a1".repeat(31)),
            String::new(),
        ),
        ("GET", format!("{}0", picture_path(0xa1)), String::new()),
        ("GET", "/v1/matching/pictures/%FF".to_owned(), String::new()),
        (
            "PUT",
            format!("/v1/matching/introductions/{secret}/reply"),
            INTERESTED.to_owned(),
        ),
        (
            "PUT",
            "/v1/matching/introductions/%FF/reply".to_owned(),
            INTERESTED.to_owned(),
        ),
        ("PUT", reply_path(id), json!({"reply": secret}).to_string()),
        ("PUT", reply_path(id), json!({"other": secret}).to_string()),
        ("PUT", reply_path(id), format!("{{\"reply\":\"{secret}")),
        ("PUT", reply_path(id), long.clone()),
        (
            "POST",
            format!("/v1/matching/introductions/{secret}/report"),
            SPAM.to_owned(),
        ),
        (
            "POST",
            report_path(id),
            json!({"reason": secret}).to_string(),
        ),
        ("POST", report_path(id), String::new()),
        ("POST", report_path(id), long),
    ] {
        let answer = send(address, Some(&token), method, &path, &body).await;
        assert_eq!(
            (answer.status, answer.json()),
            (
                400,
                json!({"code": "invalid_request", "message": "invalid request"})
            ),
            "{method} {path}"
        );
        assert_eq!(answer.header("cache-control"), None);
        assert!(!answer.head.contains(secret));
    }
}

#[tokio::test]
async fn limits_are_per_account_and_per_kind_of_route() {
    let world = World::start().await;
    let (first, first_token) = world.person("limit_first").await;
    let (second, second_token) = world.person("limit_second").await;
    let address = world.serve(true, &[first, second]).await;
    let id = Uuid::now_v7();
    // Nothing of this exists, and refused requests count as well.
    let kinds = [
        ("GET", "/v1/matching/pictures/bad".to_owned(), "", 300, 400),
        ("GET", INTRODUCTION.to_owned(), "", 60, 404),
        ("PUT", reply_path(id), INTERESTED, 30, 404),
        ("POST", report_path(id), SPAM, 30, 404),
    ];
    for (method, path, body, allowed, status) in &kinds {
        for _ in 0..*allowed {
            let answer = send(address, Some(&first_token), method, path, body).await;
            assert_eq!(answer.status, *status, "{method} {path}");
        }
        let limited = send(address, Some(&first_token), method, path, body).await;
        limited.assert_error(429, "rate_limited", path);
        assert_eq!(limited.header("retry-after"), Some("60"));
        let other = send(address, Some(&second_token), method, path, body).await;
        assert_eq!(other.status, *status, "{method} {path}");
    }
    world.clock.store(60, Ordering::SeqCst);
    for (method, path, body, _, status) in &kinds {
        let answer = send(address, Some(&first_token), method, path, body).await;
        assert_eq!(answer.status, *status, "{method} {path}");
    }
}

/// The job never looks at the switch: data stays removable after Memes was turned off.
#[tokio::test]
async fn cleanup_job_removes_a_left_period_and_stops_with_the_server() {
    let world = World::start().await;
    let (left, _) = world.person("left").await;
    let (stays, _) = world.person("stays").await;
    let left_member = member(&world.pool, left, "Left").await;
    let open_member = member(&world.pool, stays, "Stays").await;
    sqlx::query("UPDATE taste_memberships SET left_at = now() - interval '1 day' WHERE id = $1")
        .bind(left_member.id)
        .execute(&world.pool)
        .await
        .unwrap();
    let job = TastePruner::new(
        TasteRemoval::new(
            PgUnitOfWork::new(world.pool.clone()),
            PgTasteRepository,
            PgConversationRepository,
            PgUserRepository::new(world.pool.clone()),
            SystemClock,
        ),
        ReportAdmin::new(PgUnitOfWork::new(world.pool.clone()), PgTasteRepository),
    );
    let stop = CancellationToken::new();
    let running = tokio::spawn(job.run(stop.clone()));
    tokio::time::timeout(Duration::from_secs(20), async {
        while world.count("SELECT count(*) FROM taste_memberships").await != 1 {
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
    assert!(!running.is_finished());
    stop.cancel();
    tokio::time::timeout(Duration::from_secs(5), running)
        .await
        .unwrap()
        .unwrap();
    let remaining: Uuid = sqlx::query_scalar("SELECT id FROM taste_memberships")
        .fetch_one(&world.pool)
        .await
        .unwrap();
    assert_eq!(remaining, open_member.id);
}
