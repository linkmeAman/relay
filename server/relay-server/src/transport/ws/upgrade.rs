//! Axum `/v1/ws` WebSocket upgrade route and socket adapter (`SEC-008`, `SEC-009`, `BE-031`, `BE-034`, `PRO-021`, `PRO-031`).

use std::{
    future::Future,
    io,
    pin::Pin,
    sync::{Arc, Mutex},
};

use axum::{
    Extension, Router,
    extract::{
        State, WebSocketUpgrade,
        ws::{CloseFrame, Message, Utf8Bytes, WebSocket},
    },
    response::{IntoResponse, Response},
    routing::get,
};
use relay_protocol::{CloseCode, http::paths, limits::MAX_FRAME_BYTES};
use tokio::{
    sync::{mpsc, oneshot},
    task::JoinSet,
};
use tokio_util::sync::CancellationToken;

use crate::{
    infrastructure::outbox::WakeBus,
    modules::auth::{AccessClaims, AuthPorts, AuthService, AuthServiceError, SessionFamily},
    transport::http::{error::ApiError, rate_limit::PeerIp, state::AppState},
};

use super::{
    ConnectionIdentity, ConnectionRegistry, EventSyncer, FrameSink, FrameSource, MessageSender,
    SendLimiter, WsFrame, WsHandler,
    connection::{ReplaceHook, spawn_reserved},
    registry::PendingConnection,
};

const INBOUND_CHANNEL_CAPACITY: usize = 16;
const OUTBOUND_CHANNEL_CAPACITY: usize = 16;

/// Fixed points of a `/v1/ws` upgrade at which an [`UpgradeHook`] is awaited.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum UpgradeStage {
    /// The access extractor accepted the token and found the session active; the
    /// connection is not yet known to the registry.
    Authenticated,
    /// The HTTP upgrade completed; the connection is not yet live in the registry.
    Upgraded,
}

/// Test seam awaited at each [`UpgradeStage`], so tests can interleave revocation
/// with an upgrade deterministically. Production composition roots never set one.
pub type UpgradeHook =
    Arc<dyn Fn(UpgradeStage) -> Pin<Box<dyn Future<Output = ()> + Send>> + Send + Sync>;

/// Shared state for WebSocket upgrades, connection tracking, and graceful shutdown.
pub struct WsState<M, S, W> {
    messaging: Arc<M>,
    sync: Arc<S>,
    wake_bus: Arc<W>,
    registry: ConnectionRegistry,
    send_limiter: SendLimiter,
    drain: CancellationToken,
    tasks: Arc<Mutex<JoinSet<io::Result<()>>>>,
    hook: Option<UpgradeHook>,
    replace_hook: Option<ReplaceHook>,
}

impl<M, S, W> Clone for WsState<M, S, W> {
    fn clone(&self) -> Self {
        Self {
            messaging: Arc::clone(&self.messaging),
            sync: Arc::clone(&self.sync),
            wake_bus: Arc::clone(&self.wake_bus),
            registry: self.registry.clone(),
            send_limiter: self.send_limiter.clone(),
            drain: self.drain.clone(),
            tasks: Arc::clone(&self.tasks),
            hook: self.hook.clone(),
            replace_hook: self.replace_hook.clone(),
        }
    }
}

impl<M, S, W> WsState<M, S, W>
where
    M: MessageSender,
    S: EventSyncer,
    W: WakeBus + 'static,
{
    /// Builds WebSocket upgrade state sharing the server's `ConnectionRegistry` and shutdown token.
    pub fn new(
        messaging: Arc<M>,
        sync: Arc<S>,
        wake_bus: Arc<W>,
        registry: ConnectionRegistry,
        drain: CancellationToken,
    ) -> Self {
        Self {
            messaging,
            sync,
            wake_bus,
            registry,
            send_limiter: SendLimiter::default(),
            drain,
            tasks: Arc::new(Mutex::new(JoinSet::new())),
            hook: None,
            replace_hook: None,
        }
    }

    /// Replaces the process-wide `message.send` limiter, e.g. with one on a test clock (`SEC-020`).
    pub fn with_send_limiter(mut self, send_limiter: SendLimiter) -> Self {
        self.send_limiter = send_limiter;
        self
    }

    /// Installs a test seam awaited at each [`UpgradeStage`] of every upgrade.
    pub fn with_upgrade_hook(mut self, hook: UpgradeHook) -> Self {
        self.hook = Some(hook);
        self
    }

    /// Installs a test seam awaited at each [`super::ReplaceStage`] of replacement close-commit.
    pub fn with_replace_hook(mut self, hook: ReplaceHook) -> Self {
        self.replace_hook = Some(hook);
        self
    }

    async fn pause_at(&self, stage: UpgradeStage) {
        if let Some(hook) = &self.hook {
            hook(stage).await;
        }
    }

    /// Signals all live WebSocket connections to drain (`4010`) and awaits tracked connection tasks (`BE-031`, `BE-034`).
    pub async fn shutdown(&self) {
        self.drain.cancel();
        let mut tasks = {
            let mut guard = self
                .tasks
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            std::mem::take(&mut *guard)
        };
        while let Some(res) = tasks.join_next().await {
            if let Err(err) = res {
                tracing::warn!(error = %err, "websocket connection task failed");
            } else if let Ok(Err(err)) = res {
                tracing::debug!(error = %err, "websocket connection ended with i/o error");
            }
        }
    }

    async fn serve_socket<P: AuthPorts>(
        &self,
        caller: AccessClaims,
        family: SessionFamily,
        pending: PendingConnection,
        auth: Arc<AuthService<P>>,
        mut socket: WebSocket,
    ) {
        self.pause_at(UpgradeStage::Upgraded).await;
        let identity = pending.identity();
        tracing::info!(
            user_id = %identity.user_id,
            device_id = %identity.device_id,
            session_id = %identity.session_id,
            "websocket connected"
        );
        let (in_tx, in_rx) = mpsc::channel(INBOUND_CHANNEL_CAPACITY);
        let (out_tx, mut out_rx) = mpsc::channel::<OutboundItem>(OUTBOUND_CHANNEL_CAPACITY);
        {
            let mut guard = self
                .tasks
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            while let Some(res) = guard.try_join_next() {
                if let Err(err) = res {
                    tracing::warn!(error = %err, "completed websocket task panicked or cancelled");
                } else if let Ok(Err(err)) = res {
                    tracing::debug!(error = %err, "completed websocket connection ended with i/o error");
                }
            }
            let messaging = Arc::clone(&self.messaging);
            let sync = Arc::clone(&self.sync);
            let wake_bus = Arc::clone(&self.wake_bus);
            let send_limiter = self.send_limiter.clone();
            spawn_reserved(
                &mut guard,
                pending,
                AxumSource(in_rx),
                AxumSink(out_tx),
                move |handle| {
                    super::authentication::AuthenticatedHandler::new(
                        WsHandler::new(identity, messaging, sync, wake_bus, send_limiter, handle),
                        auth,
                        caller,
                        family,
                        super::authentication::REFRESH_GRACE,
                    )
                },
                self.drain.clone(),
                self.replace_hook.clone(),
            );
        }

        loop {
            let permit = tokio::select! {
                biased;
                item = out_rx.recv() => {
                    if !send_outbound_item(&mut socket, item).await {
                        break;
                    }
                    continue;
                }
                permit = in_tx.reserve() => {
                    match permit {
                        Ok(permit) => permit,
                        Err(_) => break,
                    }
                }
            };

            tokio::select! {
                biased;
                item = out_rx.recv() => {
                    drop(permit);
                    if !send_outbound_item(&mut socket, item).await {
                        break;
                    }
                }
                inbound = socket.recv() => {
                    match inbound {
                        Some(Ok(msg)) => {
                            let frame = match msg {
                                Message::Text(text) => WsFrame::Text(text.to_string()),
                                // axum/tungstenite already replies to Ping; forward as Pong to reset idle timer.
                                Message::Ping(data) => WsFrame::Pong(data.to_vec()),
                                Message::Pong(data) => WsFrame::Pong(data.to_vec()),
                                Message::Close(frame) => WsFrame::Close(frame.map(|f| f.code)),
                                Message::Binary(_) => WsFrame::Text(String::new()),
                            };
                            permit.send(Ok(frame));
                        }
                        Some(Err(err)) => {
                            permit.send(Err(io::Error::other(err)));
                            break;
                        }
                        None => break,
                    }
                }
            }
        }
    }
}

async fn send_outbound_item(socket: &mut WebSocket, item: Option<OutboundItem>) -> bool {
    match item {
        Some(OutboundItem::Frame(msg)) => socket.send(msg).await.is_ok(),
        Some(OutboundItem::Close(close, ack)) => {
            let _ = socket.send(Message::Close(close)).await;
            let _ = ack.send(());
            false
        }
        None => false,
    }
}

enum OutboundItem {
    Frame(Message),
    Close(Option<CloseFrame>, oneshot::Sender<()>),
}

struct AxumSource(mpsc::Receiver<io::Result<WsFrame>>);

impl FrameSource for AxumSource {
    async fn next(&mut self) -> io::Result<Option<WsFrame>> {
        self.0.recv().await.transpose()
    }
}

struct AxumSink(mpsc::Sender<OutboundItem>);

impl FrameSink for AxumSink {
    async fn send(&mut self, frame: WsFrame) -> io::Result<()> {
        match frame {
            WsFrame::Close(code) => {
                let (ack_tx, ack_rx) = oneshot::channel();
                let close = code.map(|code| CloseFrame {
                    code,
                    reason: Utf8Bytes::default(),
                });
                self.0
                    .send(OutboundItem::Close(close, ack_tx))
                    .await
                    .map_err(|_| io::Error::new(io::ErrorKind::BrokenPipe, "socket closed"))?;
                let _ = ack_rx.await;
                Ok(())
            }
            WsFrame::Text(text) => self
                .0
                .send(OutboundItem::Frame(Message::Text(text.into())))
                .await
                .map_err(|_| io::Error::new(io::ErrorKind::BrokenPipe, "socket closed")),
            WsFrame::Ping(data) => self
                .0
                .send(OutboundItem::Frame(Message::Ping(data.into())))
                .await
                .map_err(|_| io::Error::new(io::ErrorKind::BrokenPipe, "socket closed")),
            WsFrame::Pong(data) => self
                .0
                .send(OutboundItem::Frame(Message::Pong(data.into())))
                .await
                .map_err(|_| io::Error::new(io::ErrorKind::BrokenPipe, "socket closed")),
        }
    }

    async fn close(&mut self, code: CloseCode) -> io::Result<()> {
        self.send(WsFrame::Close(Some(code.as_u16()))).await
    }
}

/// Returns the authenticated `GET /v1/ws` router.
pub fn router<P, M, S, W>(state: AppState<P>, ws: WsState<M, S, W>) -> Router
where
    P: AuthPorts,
    M: MessageSender,
    S: EventSyncer,
    W: WakeBus + 'static,
{
    Router::new()
        .route(paths::WS, get(upgrade::<P, M, S, W>))
        // Runs before every extractor of `upgrade`, so a refused connect costs no
        // token verification or session lookup (SEC-021).
        .route_layer(axum::middleware::from_fn_with_state(
            state.clone(),
            connect_limit::<P>,
        ))
        .layer(Extension(ws))
        .with_state(state)
}

/// `SEC-021`: at most 20 connects per minute per peer IP, refused with `429`
/// `rate_limited` and `Retry-After` before any auth work. The other half of `SEC-021`,
/// at most five active devices per user, is `MAX_ACTIVE_DEVICES` at login: every
/// socket authenticates as one active device, and a device holds one live socket.
async fn connect_limit<P: AuthPorts>(
    State(state): State<AppState<P>>,
    peer: PeerIp,
    request: axum::extract::Request,
    next: axum::middleware::Next,
) -> Response {
    match state.rate_limits.check_ws_connect(peer) {
        Ok(()) => next.run(request).await,
        Err(limited) => limited.into_response(),
    }
}

async fn upgrade<P, M, S, W>(
    caller: AccessClaims,
    State(state): State<AppState<P>>,
    Extension(ws_state): Extension<WsState<M, S, W>>,
    ws: WebSocketUpgrade,
) -> Response
where
    P: AuthPorts,
    M: MessageSender,
    S: EventSyncer,
    W: WakeBus + 'static,
{
    ws_state.pause_at(UpgradeStage::Authenticated).await;
    // Bind the socket to its refresh-token family so in-band refreshes from rotated
    // sessions are accepted and family revocation still reaches it (ADR-017).
    let family = match state.auth.session_family(caller.session_id).await {
        Ok(family) => family,
        Err(err) => return refuse(&caller, "session_family", err),
    };
    // SEC-011, PRO-033: the extractor checked the session before the registry knew
    // this connection, so a revocation since then kicked nothing. Reserve first, then
    // re-read: a revocation committed before the re-read is refused here, and one
    // committed after it finds the reservation, which then closes with 4002 and never
    // displaces the device's live connection.
    let pending = ws_state.registry.reserve(ConnectionIdentity {
        user_id: caller.user_id,
        device_id: caller.device_id,
        session_id: caller.session_id,
        family: Some(family),
    });
    if let Err(err) = state.auth.session_active(caller.session_id).await {
        return refuse(&caller, "session_recheck", err);
    }
    ws.max_frame_size(MAX_FRAME_BYTES)
        .max_message_size(MAX_FRAME_BYTES)
        .on_upgrade(move |socket| async move {
            ws_state
                .serve_socket(caller, family, pending, state.auth, socket)
                .await;
        })
}

/// Maps a refused upgrade to its unchanged HTTP error, logging the failed `stage` of an
/// internal failure with connection IDs only; the storage cause is logged under
/// `relay::storage` (OPS-008, SEC-001).
fn refuse(caller: &AccessClaims, stage: &'static str, err: AuthServiceError) -> Response {
    let error = ApiError::from(err);
    if error == ApiError::Internal {
        tracing::warn!(
            stage,
            error = error.code(),
            user_id = %caller.user_id,
            device_id = %caller.device_id,
            session_id = %caller.session_id,
            "websocket upgrade failed"
        );
    }
    error.into_response()
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use crate::{
        infrastructure::outbox::InProcessWakeBus,
        modules::{
            auth::{
                self, AccessClaims, AuthError, AuthPorts, AuthService, AuthenticatedCaller,
                PasswordHasherPool, TokenKeyring,
                email::RecordingEmailSender,
                ports::{NewSession, RotateOutcome, RotatedSession, SessionRepository},
                testing::{Fake, TxFake, harness},
            },
            devices::DeviceService,
            messaging::{MessagingError, SendCommand, SendOutcome},
            sync::{EventPage, SyncError},
            uow::StorageError,
            users::UserService,
        },
        transport::http::error::ApiError,
    };
    use axum::{extract::FromRequestParts, http::Request};
    use relay_domain::{DeviceId, EventSeq, SessionId, SystemClock, UserId, UuidV7Generator};
    use sqlx::types::Uuid;
    use time::OffsetDateTime;

    struct UnusedSender;
    impl MessageSender for UnusedSender {
        async fn send(
            &self,
            _: UserId,
            _: DeviceId,
            _: SendCommand,
        ) -> Result<SendOutcome, MessagingError> {
            Err(MessagingError::NotFound)
        }
    }

    struct UnusedSyncer;
    impl EventSyncer for UnusedSyncer {
        async fn page(&self, _: UserId, _: EventSeq, _: usize) -> Result<EventPage, SyncError> {
            Err(SyncError::ResetRequired { head: EventSeq(0) })
        }
    }

    // Exercise the production coordinator and WsState task ownership without network I/O.
    async fn assert_server_completion_preserves_drain(early: bool, fail: bool) {
        struct Pending;
        impl FrameSource for Pending {
            async fn next(&mut self) -> io::Result<Option<WsFrame>> {
                std::future::pending().await
            }
        }
        impl super::super::InboundHandler for Pending {
            async fn handle(&mut self, _: String) -> io::Result<Option<WsFrame>> {
                unreachable!()
            }
        }
        struct HeldClose {
            entered: Arc<tokio::sync::Notify>,
            release: Option<oneshot::Receiver<()>>,
            closed: Option<oneshot::Sender<u16>>,
        }
        impl FrameSink for HeldClose {
            async fn send(&mut self, _: WsFrame) -> io::Result<()> {
                unreachable!()
            }
            async fn close(&mut self, code: CloseCode) -> io::Result<()> {
                self.entered.notify_one();
                self.release.take().unwrap().await.unwrap();
                self.closed.take().unwrap().send(code.as_u16()).unwrap();
                Ok(())
            }
        }

        let registry = ConnectionRegistry::default();
        let drain = CancellationToken::new();
        let ws = WsState::new(
            Arc::new(UnusedSender),
            Arc::new(UnusedSyncer),
            Arc::new(InProcessWakeBus::default()),
            registry.clone(),
            drain.clone(),
        );
        let entered = Arc::new(tokio::sync::Notify::new());
        let (release_tx, release_rx) = oneshot::channel();
        let (closed_tx, closed_rx) = oneshot::channel();
        super::super::spawn(
            &mut ws.tasks.lock().unwrap(),
            registry.clone(),
            ConnectionIdentity {
                user_id: UserId(Uuid::from_u128(1)),
                device_id: relay_domain::DeviceId(Uuid::from_u128(2)),
                session_id: SessionId(Uuid::from_u128(3)),
                family: None,
            },
            Pending,
            HeldClose {
                entered: entered.clone(),
                release: Some(release_rx),
                closed: Some(closed_tx),
            },
            Pending,
            drain,
        );
        let pool = sqlx::postgres::PgPoolOptions::new()
            .connect_lazy("postgres://localhost/relay")
            .unwrap();
        let readiness = crate::transport::http::ReadinessState::new(pool);
        let accept = CancellationToken::new();
        let (server_tx, server_rx) = oneshot::channel();
        let (finished_tx, finished_rx) = oneshot::channel();
        let server = async {
            server_rx.await.unwrap();
            finished_tx.send(()).unwrap();
            if fail {
                Err(io::Error::other("test server failure"))
            } else {
                Ok(())
            }
        };
        let shutdown = async {
            if early {
                std::future::pending::<()>().await;
            }
        };
        let coordinator = crate::bootstrap::finish_ordered_drain(
            server,
            readiness.clone(),
            accept.clone(),
            shutdown,
            async || {},
            ws.shutdown(),
        );
        tokio::pin!(coordinator);
        let mut server_tx = Some(server_tx);
        if early {
            server_tx.take().unwrap().send(()).unwrap();
        }
        assert!(futures_util::poll!(&mut coordinator).is_pending());
        entered.notified().await;
        assert!(!readiness.is_ready());
        assert!(accept.is_cancelled());
        assert_eq!(registry.len(), 1, "tracked socket is held inside close");
        assert!(
            ws.tasks.lock().unwrap().is_empty(),
            "drain owns the task set"
        );
        if let Some(tx) = server_tx {
            tx.send(()).unwrap();
        }
        // Poll the server to completion while the tracked socket still cannot finish.
        assert!(futures_util::poll!(&mut coordinator).is_pending());
        finished_rx.await.unwrap();
        assert_eq!(registry.len(), 1);
        release_tx.send(()).unwrap();
        let result = coordinator.await;
        assert_eq!(result.is_err(), fail);
        if let Err(err) = result {
            assert_eq!(err.to_string(), "test server failure");
        }
        assert_eq!(closed_rx.await.unwrap(), 4010);
        assert!(registry.is_empty(), "tracked connection task completed");
        assert!(ws.tasks.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn http_completion_does_not_cancel_tracked_socket_drain() {
        assert_server_completion_preserves_drain(false, false).await;
    }

    #[tokio::test]
    async fn http_error_does_not_cancel_tracked_socket_drain() {
        assert_server_completion_preserves_drain(false, true).await;
    }

    #[tokio::test]
    async fn early_http_error_still_completes_tracked_socket_drain() {
        assert_server_completion_preserves_drain(true, true).await;
    }

    #[tokio::test]
    async fn websocket_connection_limits_refuse_the_21st_connect_in_a_minute_before_auth() {
        use tokio_tungstenite::tungstenite::{Error as WsClientError, client::IntoClientRequest};
        let (auth, _email, _fake) = harness();
        let state = AppState::new(Arc::new(auth));
        let ws_state = WsState::new(
            Arc::new(UnusedSender),
            Arc::new(UnusedSyncer),
            Arc::new(InProcessWakeBus::default()),
            ConnectionRegistry::default(),
            CancellationToken::new(),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("ws://{}{}", listener.local_addr().unwrap(), paths::WS);
        let stop = CancellationToken::new();
        let server = tokio::spawn(crate::transport::http::serve(
            listener,
            router(state, ws_state.clone()),
            stop.clone(),
        ));
        let refused = |result: Result<_, WsClientError>| {
            let error = result.map(|_| ()).unwrap_err();
            assert!(matches!(error, WsClientError::Http(_)), "{error}");
            match error {
                WsClientError::Http(response) => Some(response),
                _ => None,
            }
            .unwrap()
        };
        // The production SEC-021 limit: 20 connects reach the token check (401 here)...
        for _ in 0..20 {
            let request = url.as_str().into_client_request().unwrap();
            let response = refused(tokio_tungstenite::connect_async(request).await);
            assert_eq!(response.status(), 401);
        }
        // ...and the 21st is refused with 429 before it, even with a bearer token.
        let mut request = url.as_str().into_client_request().unwrap();
        request.headers_mut().insert(
            axum::http::header::AUTHORIZATION,
            "Bearer invalid-token".parse().unwrap(),
        );
        let response = refused(tokio_tungstenite::connect_async(request).await);
        assert_eq!(response.status(), 429);
        // The first connect leaves the rolling minute 60 s after it, less the loop time.
        let retry_after: u64 = response.headers()["retry-after"]
            .to_str()
            .unwrap()
            .parse()
            .unwrap();
        assert!((58..=60).contains(&retry_after), "{retry_after}");
        let body: serde_json::Value =
            serde_json::from_slice(response.body().as_deref().unwrap()).unwrap();
        assert_eq!(body["code"], "rate_limited");
        stop.cancel();
        server.await.unwrap().unwrap();
        ws_state.shutdown().await;
    }

    #[tokio::test]
    async fn ws_upgrade_rejects_missing_invalid_and_query_string_tokens() {
        let (auth, _email, _fake) = harness();
        let state = AppState::new(Arc::new(auth));
        let ws_state = WsState::new(
            Arc::new(UnusedSender),
            Arc::new(UnusedSyncer),
            Arc::new(InProcessWakeBus::default()),
            ConnectionRegistry::default(),
            CancellationToken::new(),
        );
        let _router = router(state.clone(), ws_state.clone());

        for uri in ["/v1/ws", "/v1/ws?token=abc"] {
            let mut parts = Request::builder().uri(uri).body(()).unwrap().into_parts().0;
            assert!(matches!(
                AuthenticatedCaller::from_request_parts(&mut parts, &state).await,
                Err(ApiError::Unauthorized)
            ));
            parts.headers.insert(
                axum::http::header::AUTHORIZATION,
                "Bearer invalid-token".parse().unwrap(),
            );
            assert!(matches!(
                AuthenticatedCaller::from_request_parts(&mut parts, &state).await,
                Err(ApiError::Unauthorized)
            ));
        }

        ws_state.shutdown().await;
    }

    struct Sessions(std::sync::atomic::AtomicBool);

    impl SessionRepository<TxFake> for Arc<Sessions> {
        async fn insert(&self, _: &mut TxFake, _: NewSession) -> Result<(), AuthError> {
            Err(StorageError.into())
        }
        async fn rotate(
            &self,
            _: &mut TxFake,
            _: &[u8; 32],
            _: RotatedSession,
            _: OffsetDateTime,
        ) -> Result<RotateOutcome, AuthError> {
            Err(StorageError.into())
        }
        async fn revoke_session(&self, _: SessionId, _: OffsetDateTime) -> Result<(), AuthError> {
            Err(StorageError.into())
        }
        async fn revoke_all_for_user(
            &self,
            _: &mut TxFake,
            _: UserId,
            _: OffsetDateTime,
        ) -> Result<(), AuthError> {
            Err(StorageError.into())
        }
        async fn is_active(&self, _: SessionId, _: OffsetDateTime) -> Result<bool, AuthError> {
            Ok(self.0.load(std::sync::atomic::Ordering::SeqCst))
        }
        /// Sessions 3 and 4 share [`FAMILY`] (4 is 3's rotation successor); 5 is another family.
        async fn family_of(&self, id: SessionId) -> Result<Option<SessionFamily>, AuthError> {
            Ok(match id.0.as_u128() {
                3 | 4 => Some(FAMILY),
                5 => Some(SessionFamily(Uuid::from_u128(200))),
                _ => None,
            })
        }
    }

    const FAMILY: SessionFamily = SessionFamily(Uuid::from_u128(100));

    struct Ports {
        fake: Fake,
        users: UserService<Fake, TxFake>,
        devices: DeviceService<Fake, Fake, Fake, SystemClock, UuidV7Generator>,
        sessions: Arc<Sessions>,
        email: RecordingEmailSender,
    }

    impl AuthPorts for Ports {
        type Uow = Fake;
        type Users = Fake;
        type Devices = Fake;
        type Revoker = Fake;
        type Sessions = Arc<Sessions>;
        type EmailCodes = Fake;
        type Email = RecordingEmailSender;
        type Clock = SystemClock;
        type Ids = UuidV7Generator;
        type Kicker = Fake;

        fn uow(&self) -> &Fake {
            &self.fake
        }
        fn users(&self) -> &UserService<Fake, TxFake> {
            &self.users
        }
        fn devices(&self) -> &DeviceService<Fake, Fake, Fake, SystemClock, UuidV7Generator> {
            &self.devices
        }
        fn sessions(&self) -> &Arc<Sessions> {
            &self.sessions
        }
        fn email_codes(&self) -> &Fake {
            &self.fake
        }
        fn email(&self) -> &RecordingEmailSender {
            &self.email
        }
        fn clock(&self) -> &SystemClock {
            &SystemClock
        }
        fn ids(&self) -> &UuidV7Generator {
            &UuidV7Generator
        }
        fn kicker(&self) -> &Fake {
            &self.fake
        }
    }

    fn refresh_state() -> (AppState<Ports>, TokenKeyring, AccessClaims, Arc<Sessions>) {
        use pasetors::{
            keys::{AsymmetricKeyPair, Generate},
            version4::V4,
        };
        let fake = Fake::default();
        let sessions = Arc::new(Sessions(std::sync::atomic::AtomicBool::new(true)));
        let ports = Ports {
            users: UserService::new(fake.clone()),
            devices: DeviceService::new(
                fake.clone(),
                fake.clone(),
                fake.clone(),
                SystemClock,
                UuidV7Generator,
            ),
            sessions: Arc::clone(&sessions),
            fake,
            email: RecordingEmailSender::default(),
        };
        let pair = AsymmetricKeyPair::<V4>::generate().unwrap();
        let verifier =
            TokenKeyring::new("test".into(), vec![("test".into(), pair.secret.clone())]).unwrap();
        let keys = TokenKeyring::new("test".into(), vec![("test".into(), pair.secret)]).unwrap();
        let now = OffsetDateTime::now_utc();
        let claims = AccessClaims {
            user_id: UserId(Uuid::from_u128(1)),
            device_id: DeviceId(Uuid::from_u128(2)),
            session_id: SessionId(Uuid::from_u128(3)),
            issued_at: now,
            expires_at: now + auth::ACCESS_TOKEN_LIFETIME,
        };
        (
            AppState::new(Arc::new(AuthService::new(
                ports,
                PasswordHasherPool::new(2),
                verifier,
                "https://relay.example".into(),
            ))),
            keys,
            claims,
            sessions,
        )
    }

    fn auth_state() -> (AppState<Ports>, String, String) {
        let (state, keys, mut claims, _) = refresh_state();
        let valid = keys.issue(&claims).unwrap();
        claims.issued_at -=
            auth::ACCESS_TOKEN_LIFETIME + auth::ACCESS_TOKEN_LEEWAY + time::Duration::seconds(1);
        claims.expires_at = claims.issued_at + auth::ACCESS_TOKEN_LIFETIME;
        let expired = keys.issue(&claims).unwrap();
        (state, valid, expired)
    }

    #[tokio::test]
    async fn ws_upgrade_auth_websocket_query_token_rejected() {
        let (state, valid, expired) = auth_state();
        let caller = {
            let mut parts = Request::builder()
                .uri("/v1/ws")
                .body(())
                .unwrap()
                .into_parts()
                .0;
            parts.headers.insert(
                axum::http::header::AUTHORIZATION,
                format!("Bearer {valid}").parse().unwrap(),
            );
            AuthenticatedCaller::from_request_parts(&mut parts, &state)
                .await
                .unwrap()
        };
        assert_eq!(caller.session_id, SessionId(Uuid::from_u128(3)));

        for (case, token) in [
            ("missing", None),
            ("invalid", Some("invalid-token")),
            ("expired", Some(expired.as_str())),
        ] {
            let mut parts = Request::builder()
                .uri("/v1/ws")
                .body(())
                .unwrap()
                .into_parts()
                .0;
            if let Some(token) = token {
                parts.headers.insert(
                    axum::http::header::AUTHORIZATION,
                    format!("Bearer {token}").parse().unwrap(),
                );
            }
            assert!(
                matches!(
                    AuthenticatedCaller::from_request_parts(&mut parts, &state).await,
                    Err(ApiError::Unauthorized)
                ),
                "{case}"
            );
        }

        // A valid access token in the query string must not authenticate the upgrade.
        let mut parts = Request::builder()
            .uri(format!("/v1/ws?token={valid}"))
            .body(())
            .unwrap()
            .into_parts()
            .0;
        assert!(matches!(
            AuthenticatedCaller::from_request_parts(&mut parts, &state).await,
            Err(ApiError::Unauthorized)
        ));
    }
    #[path = "refresh_tests.rs"]
    mod refresh_tests;
}
