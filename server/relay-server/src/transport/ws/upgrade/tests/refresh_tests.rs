use super::*;
use crate::transport::ws::{
    InboundHandler,
    authentication::{AuthenticatedHandler, REFRESH_GRACE},
    spawn_with,
    test_wait::run_with_deadline,
};
use relay_protocol::{AuthRefresh, Envelope, FrameType};
use std::{sync::atomic::Ordering, time::Duration};
use tokio::time::{Instant, advance};

struct Source(mpsc::Receiver<io::Result<WsFrame>>);
impl FrameSource for Source {
    async fn next(&mut self) -> io::Result<Option<WsFrame>> {
        self.0.recv().await.transpose()
    }
}
struct Sink(mpsc::Sender<WsFrame>);
impl FrameSink for Sink {
    async fn send(&mut self, frame: WsFrame) -> io::Result<()> {
        self.0.send(frame).await.map_err(io::Error::other)
    }
    async fn close(&mut self, code: CloseCode) -> io::Result<()> {
        self.send(WsFrame::Close(Some(code.as_u16()))).await
    }
}

struct Fixture {
    tasks: JoinSet<io::Result<()>>,
    registry: ConnectionRegistry,
    input: mpsc::Sender<io::Result<WsFrame>>,
    output: mpsc::Receiver<WsFrame>,
    deadline: Instant,
}

impl Fixture {
    async fn new(state: AppState<Ports>, claims: AccessClaims, grace: Duration) -> Self {
        let identity = ConnectionIdentity {
            user_id: claims.user_id,
            device_id: claims.device_id,
            session_id: claims.session_id,
            family: Some(FAMILY),
        };
        let registry = ConnectionRegistry::default();
        let mut tasks = JoinSet::new();
        let (input, source) = mpsc::channel(8);
        let (sink, output) = mpsc::channel(16);
        let mut deadline = None;
        spawn_with(
            &mut tasks,
            registry.clone(),
            identity,
            Source(source),
            Sink(sink),
            |handle| {
                let handler = AuthenticatedHandler::new(
                    WsHandler::new(
                        identity,
                        Arc::new(UnusedSender),
                        Arc::new(UnusedSyncer),
                        Arc::new(UnusedReceipts),
                        Arc::new(InProcessWakeBus::default()),
                        SendLimiter::default(),
                        handle,
                    ),
                    state.auth,
                    claims,
                    FAMILY,
                    grace,
                );
                deadline = handler.auth_deadline();
                handler
            },
            CancellationToken::new(),
        );
        tokio::task::yield_now().await;
        Self {
            tasks,
            registry,
            input,
            output,
            deadline: deadline.unwrap(),
        }
    }

    async fn refresh(&self, token: &str) {
        self.input
            .send(Ok(WsFrame::Text(
                serde_json::to_string(&Envelope {
                    version: relay_protocol::PROTOCOL_VERSION,
                    frame_type: FrameType::AuthRefresh,
                    request_id: Some(Uuid::now_v7()),
                    payload: AuthRefresh {
                        access_token: token.into(),
                    },
                })
                .unwrap(),
            )))
            .await
            .unwrap();
        tokio::task::yield_now().await;
    }

    async fn closed_4001(mut self) {
        assert_eq!(self.output.recv().await, Some(WsFrame::Close(Some(4001))));
        self.tasks.join_next().await.unwrap().unwrap().unwrap();
        assert!(self.registry.is_empty());
        assert!(self.output.try_recv().is_err());
    }
}

fn near_expiry(claims: &AccessClaims) -> AccessClaims {
    let mut claims = claims.clone();
    claims.expires_at = OffsetDateTime::now_utc() + time::Duration::seconds(1);
    claims.issued_at = claims.expires_at - auth::ACCESS_TOKEN_LIFETIME;
    claims
}

/// Receives the next text or close frame, skipping the heartbeat traffic in between.
async fn recv_skipping_heartbeats(output: &mut mpsc::Receiver<WsFrame>) -> WsFrame {
    loop {
        match output.recv().await.unwrap() {
            WsFrame::Ping(_) | WsFrame::Pong(_) => {}
            frame => return frame,
        }
    }
}

#[tokio::test(start_paused = true)]
async fn ws_auth_refresh_envelope_validation_requires_request_id() {
    let (state, keys, claims, _) = refresh_state();
    let mut f = Fixture::new(state, near_expiry(&claims), REFRESH_GRACE).await;
    let deadline = f.deadline;
    f.input
        .send(Ok(WsFrame::Text(
            serde_json::json!({
                "version": relay_protocol::PROTOCOL_VERSION,
                "type": "auth.refresh",
                "payload": { "access_token": keys.issue(&claims).unwrap() },
            })
            .to_string(),
        )))
        .await
        .unwrap();

    // Rejected as an invalid frame instead of refreshing, and the connection stays open.
    let err = recv_skipping_heartbeats(&mut f.output).await;
    assert!(
        matches!(err, WsFrame::Text(_)),
        "expected an error text frame, got {err:?}"
    );
    let WsFrame::Text(raw) = err else {
        return;
    };
    let parsed: serde_json::Value = serde_json::from_str(&raw).unwrap();
    assert_eq!(parsed["type"], "error");
    assert!(parsed.get("request_id").is_none());
    assert_eq!(parsed["payload"]["code"], "invalid_frame");
    assert_eq!(parsed["payload"]["retryable"], false);
    assert_eq!(f.registry.len(), 1);

    // The session was not refreshed: the original deadline still closes the connection with 4001.
    advance(deadline - Instant::now() + Duration::from_secs(1)).await;
    assert_eq!(
        recv_skipping_heartbeats(&mut f.output).await,
        WsFrame::Close(Some(4001))
    );
    f.tasks.join_next().await.unwrap().unwrap().unwrap();
    assert!(f.registry.is_empty());
}

#[tokio::test(start_paused = true)]
async fn ws_auth_refresh_extends_connection_past_expiry() {
    let (state, keys, claims, _) = refresh_state();
    let mut f = Fixture::new(state, near_expiry(&claims), REFRESH_GRACE).await;
    advance(Duration::from_secs(2)).await;
    // Refresh during grace: successful refresh sends no acknowledgement.
    f.refresh(&keys.issue(&claims).unwrap()).await;
    advance(f.deadline - Instant::now() + Duration::from_secs(1)).await;
    tokio::task::yield_now().await;
    assert_eq!(f.registry.len(), 1);
    while let Ok(frame) = f.output.try_recv() {
        assert!(matches!(frame, WsFrame::Ping(_)));
    }
    f.input.send(Ok(WsFrame::Close(Some(1000)))).await.unwrap();
    assert_eq!(f.output.recv().await, Some(WsFrame::Close(Some(1000))));
    f.tasks.join_next().await.unwrap().unwrap().unwrap();
    assert!(f.registry.is_empty());
}

/// `POST /v1/auth/refresh` rotates into a new session of the same family, so the
/// in-band token names the successor session; the socket must accept it (ADR-017).
#[tokio::test(start_paused = true)]
async fn ws_auth_refresh_accepts_rotated_session_in_same_family() {
    let (state, keys, claims, _) = refresh_state();
    let mut f = Fixture::new(state, near_expiry(&claims), REFRESH_GRACE).await;
    let mut rotated = claims.clone();
    rotated.session_id = SessionId(Uuid::from_u128(4));
    f.refresh(&keys.issue(&rotated).unwrap()).await;
    // A second refresh from the successor chain keeps working too.
    rotated.session_id = SessionId(Uuid::from_u128(3));
    f.refresh(&keys.issue(&rotated).unwrap()).await;
    advance(f.deadline - Instant::now() + Duration::from_secs(1)).await;
    tokio::task::yield_now().await;
    assert_eq!(f.registry.len(), 1);
    while let Ok(frame) = f.output.try_recv() {
        assert!(matches!(frame, WsFrame::Ping(_)));
    }
    f.input.send(Ok(WsFrame::Close(Some(1000)))).await.unwrap();
    assert_eq!(f.output.recv().await, Some(WsFrame::Close(Some(1000))));
    f.tasks.join_next().await.unwrap().unwrap().unwrap();
    assert!(f.registry.is_empty());
}

/// Revoking the family closes the socket with 4002 after it moved to a successor session.
#[tokio::test(start_paused = true)]
async fn ws_family_revocation_closes_socket_after_in_band_refresh() {
    let (state, keys, claims, _) = refresh_state();
    let mut f = Fixture::new(state, claims.clone(), REFRESH_GRACE).await;
    let mut rotated = claims.clone();
    rotated.session_id = SessionId(Uuid::from_u128(4));
    f.refresh(&keys.issue(&rotated).unwrap()).await;
    f.registry
        .revoke_family(SessionFamily(Uuid::from_u128(200)));
    tokio::task::yield_now().await;
    assert!(f.output.try_recv().is_err());
    f.registry.revoke_family(FAMILY);
    assert_eq!(
        recv_skipping_heartbeats(&mut f.output).await,
        WsFrame::Close(Some(4002))
    );
    f.tasks.join_next().await.unwrap().unwrap().unwrap();
    assert!(f.registry.is_empty());
}

#[tokio::test(start_paused = true)]
async fn websocket_refresh_grace_closes_4001_after_grace() {
    assert_eq!(REFRESH_GRACE, Duration::from_secs(30));
    let (state, _, claims, _) = refresh_state();
    let mut f = Fixture::new(state, near_expiry(&claims), REFRESH_GRACE).await;
    advance(f.deadline - Instant::now() - Duration::from_millis(1)).await;
    tokio::task::yield_now().await;
    assert_eq!(f.registry.len(), 1);
    while let Ok(frame) = f.output.try_recv() {
        assert!(matches!(frame, WsFrame::Ping(_)));
    }
    advance(Duration::from_millis(1)).await;
    f.closed_4001().await;
}

#[tokio::test(start_paused = true)]
async fn ws_auth_refresh_rejects_other_session_token() {
    for field in ["session", "family", "device", "user"] {
        let (state, keys, claims, _) = refresh_state();
        let f = Fixture::new(state, claims.clone(), REFRESH_GRACE).await;
        let mut other = claims;
        match field {
            "session" => other.session_id = SessionId(Uuid::from_u128(99)),
            "family" => other.session_id = SessionId(Uuid::from_u128(5)),
            "device" => other.device_id = DeviceId(Uuid::from_u128(99)),
            _ => other.user_id = UserId(Uuid::from_u128(99)),
        }
        f.refresh(&keys.issue(&other).unwrap()).await;
        f.closed_4001().await;
    }
}

#[tokio::test(start_paused = true)]
async fn ws_auth_refresh_rejects_invalid_token() {
    let (state, _, claims, _) = refresh_state();
    let f = Fixture::new(state, claims, REFRESH_GRACE).await;
    f.refresh("invalid-token").await;
    f.closed_4001().await;
}

#[tokio::test(start_paused = true)]
async fn ws_auth_refresh_rejects_expired_unknown_key_and_revoked_tokens() {
    for case in ["expired", "unknown_key", "bad_signature", "revoked"] {
        let (state, keys, mut claims, sessions) = refresh_state();
        let f = Fixture::new(state, claims.clone(), REFRESH_GRACE).await;
        let token = match case {
            "expired" => {
                claims.expires_at = OffsetDateTime::now_utc()
                    - auth::ACCESS_TOKEN_LEEWAY
                    - time::Duration::seconds(1);
                claims.issued_at = claims.expires_at - auth::ACCESS_TOKEN_LIFETIME;
                keys.issue(&claims).unwrap()
            }
            "unknown_key" | "bad_signature" => {
                use pasetors::{
                    keys::{AsymmetricKeyPair, Generate},
                    version4::V4,
                };
                let pair = AsymmetricKeyPair::<V4>::generate().unwrap();
                let kid = if case == "unknown_key" {
                    "other"
                } else {
                    "test"
                };
                TokenKeyring::new(kid.into(), vec![(kid.into(), pair.secret)])
                    .unwrap()
                    .issue(&claims)
                    .unwrap()
            }
            _ => {
                sessions.0.store(false, Ordering::SeqCst);
                keys.issue(&claims).unwrap()
            }
        };
        f.refresh(&token).await;
        f.closed_4001().await;
    }
}

#[test]
fn ws_auth_refresh_debug_redacts_token() {
    let token = "sensitive-refresh-access-token";
    let payload = AuthRefresh {
        access_token: token.into(),
    };
    let frame = WsFrame::Text(
        serde_json::to_string(&Envelope {
            version: relay_protocol::PROTOCOL_VERSION,
            frame_type: FrameType::AuthRefresh,
            request_id: None,
            payload: &payload,
        })
        .unwrap(),
    );
    for debug in [format!("{payload:?}"), format!("{frame:?}")] {
        assert!(!debug.contains(token));
        assert!(debug.contains("[REDACTED]"));
    }
}

#[tokio::test]
async fn ws_upgrade_records_access_token_expiry() {
    let (state, keys, claims, _) = refresh_state();
    let token = keys.issue(&claims).unwrap();
    let mut parts = Request::builder()
        .uri("/v1/ws")
        .header(axum::http::header::AUTHORIZATION, format!("Bearer {token}"))
        .body(())
        .unwrap()
        .into_parts()
        .0;
    let extracted = AccessClaims::from_request_parts(&mut parts, &state)
        .await
        .unwrap();
    assert_eq!(extracted, claims);
}

#[tokio::test(start_paused = true)]
async fn ws_auth_refresh_rejects_malformed_payload() {
    let (state, _, claims, _) = refresh_state();
    let f = Fixture::new(state, claims, REFRESH_GRACE).await;
    f.input
        .send(Ok(WsFrame::Text(
            serde_json::json!({
                "version": relay_protocol::PROTOCOL_VERSION,
                "type": "auth.refresh",
                "request_id": Uuid::now_v7(),
                "payload": {"access_token": 42},
            })
            .to_string(),
        )))
        .await
        .unwrap();
    f.closed_4001().await;
}

#[tokio::test(start_paused = true)]
async fn ws_auth_refresh_new_deadline_also_expires() {
    let (state, keys, mut claims, _) = refresh_state();
    let mut f = Fixture::new(state, near_expiry(&claims), Duration::from_secs(5)).await;
    claims.expires_at = OffsetDateTime::now_utc() + time::Duration::seconds(30);
    claims.issued_at = claims.expires_at - auth::ACCESS_TOKEN_LIFETIME;
    f.refresh(&keys.issue(&claims).unwrap()).await;
    advance(f.deadline - Instant::now() + Duration::from_secs(1)).await;
    tokio::task::yield_now().await;
    assert_eq!(f.registry.len(), 1);
    assert!(f.output.try_recv().is_err());
    advance(Duration::from_secs(14)).await;
    tokio::task::yield_now().await;
    assert_eq!(f.output.recv().await, Some(WsFrame::Ping(vec![])));
    advance(Duration::from_secs(16)).await;
    f.closed_4001().await;
}

/// The wrapper must pass on both halves of a wake, and the token deadline still ends a blocked page.
#[test]
fn authenticated_handler_forwards_wakes_and_expiry_drops_a_blocked_page() {
    struct OwesPages {
        owed: usize,
        pages: mpsc::Sender<()>,
    }
    impl InboundHandler for OwesPages {
        async fn handle(&mut self, _: String) -> io::Result<Option<WsFrame>> {
            Ok(None)
        }
        async fn next_wake(&mut self) -> io::Result<()> {
            if self.owed == 0 {
                std::future::pending::<()>().await;
            }
            Ok(())
        }
        async fn catch_up(&mut self) -> io::Result<()> {
            self.pages.try_send(()).unwrap();
            self.owed -= 1;
            if self.owed == 0 {
                std::future::pending::<()>().await;
            }
            Ok(())
        }
    }

    run_with_deadline(async {
        let (state, _, claims, _) = refresh_state();
        let identity = ConnectionIdentity {
            user_id: claims.user_id,
            device_id: claims.device_id,
            session_id: claims.session_id,
            family: Some(FAMILY),
        };
        let registry = ConnectionRegistry::default();
        let mut tasks = JoinSet::new();
        let (_input, source) = mpsc::channel(8);
        let (sink, mut output) = mpsc::channel(16);
        let (pages, mut read) = mpsc::channel(8);
        let claims = near_expiry(&claims);
        spawn_with(
            &mut tasks,
            registry.clone(),
            identity,
            Source(source),
            Sink(sink),
            |_| {
                let inner = OwesPages { owed: 2, pages };
                AuthenticatedHandler::new(inner, state.auth, claims, FAMILY, Duration::from_secs(5))
            },
            CancellationToken::new(),
        );
        for _ in 0..2 {
            let page = tokio::time::timeout(Duration::from_secs(1), read.recv()).await;
            assert!(page.unwrap().is_some(), "both owed pages must be read");
        }
        assert_eq!(
            recv_skipping_heartbeats(&mut output).await,
            WsFrame::Close(Some(4001))
        );
        tasks.join_next().await.unwrap().unwrap().unwrap();
        assert!(registry.is_empty());
    });
}

#[tokio::test]
async fn authenticated_handler_forwards_safety_poll_methods() {
    struct Polling(bool);
    impl InboundHandler for Polling {
        async fn handle(&mut self, _: String) -> io::Result<Option<WsFrame>> {
            Ok(None)
        }
        fn poll_phase(&self) -> Duration {
            Duration::from_secs(9)
        }
        fn poll_pending(&self) -> bool {
            self.0
        }
        async fn safety_poll(&mut self, start: bool) -> io::Result<()> {
            self.0 = start;
            Ok(())
        }
        async fn catch_up(&mut self) -> io::Result<()> {
            unreachable!()
        }
    }
    let (state, _, claims, _) = refresh_state();
    let mut handler = AuthenticatedHandler::new(
        Polling(false),
        state.auth,
        claims,
        FAMILY,
        Duration::from_secs(5),
    );
    assert_eq!(handler.poll_phase(), Duration::from_secs(9));
    assert!(!handler.poll_pending());
    handler.safety_poll(true).await.unwrap();
    assert!(handler.poll_pending());
    handler.safety_poll(false).await.unwrap();
    assert!(!handler.poll_pending());
}
