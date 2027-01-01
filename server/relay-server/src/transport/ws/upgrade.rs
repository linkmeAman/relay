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
    sync::{mpsc, oneshot, watch},
    task::JoinSet,
    time::{Instant, sleep_until},
};
use tokio_util::sync::CancellationToken;

use crate::{
    infrastructure::outbox::WakeBus,
    modules::auth::{AccessClaims, AuthPorts, AuthService, AuthServiceError, SessionFamily},
    transport::http::{error::ApiError, rate_limit::PeerIp, state::AppState},
};

#[cfg(not(test))]
use super::connection::spawn_reserved;
#[cfg(test)]
use super::connection::{ReplaceHook, spawn_reserved_with_hook};
use super::{
    ConnectionHandle, ConnectionIdentity, ConnectionRegistry, EventSyncer, FrameSink, FrameSource,
    MessageSender, ReceiptWriter, SendLimiter, WsFrame, WsHandler,
    metrics::{
        CloseOutcome, CloseReason, InMemoryCloseMetrics, NoopSafetyPollMetrics, SafetyPollMetrics,
        WsCloseMetrics,
    },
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
pub struct WsState<M, S, R, W> {
    messaging: Arc<M>,
    sync: Arc<S>,
    receipts: Arc<R>,
    wake_bus: Arc<W>,
    registry: ConnectionRegistry,
    send_limiter: SendLimiter,
    drain: CancellationToken,
    tasks: Arc<Mutex<JoinSet<io::Result<()>>>>,
    close_metrics: Arc<dyn WsCloseMetrics>,
    poll_metrics: Arc<dyn SafetyPollMetrics>,
    hook: Option<UpgradeHook>,
    require_whole_author_parked: bool,
    #[cfg(test)]
    before_admit_hook: Option<BeforeAdmitHook>,
    #[cfg(test)]
    replace_hook: Option<ReplaceHook>,
    #[cfg(test)]
    write_probe: Option<WriteBlockProbe>,
}

#[cfg(test)]
type BeforeAdmitHook = Arc<dyn Fn() -> Pin<Box<dyn Future<Output = ()> + Send>> + Send + Sync>;

#[cfg(test)]
#[derive(Clone, Default)]
pub(super) struct WriteBlockProbe {
    pub sink_accepted: Arc<tokio::sync::Notify>,
    pub sink_full: Arc<tokio::sync::Notify>,
    pub sink_closed: Arc<tokio::sync::Notify>,
    pub write_pending: Arc<std::sync::atomic::AtomicBool>,
    pub write_blocked: Arc<tokio::sync::Notify>,
}

impl<M, S, R, W> Clone for WsState<M, S, R, W> {
    fn clone(&self) -> Self {
        Self {
            messaging: Arc::clone(&self.messaging),
            sync: Arc::clone(&self.sync),
            receipts: Arc::clone(&self.receipts),
            wake_bus: Arc::clone(&self.wake_bus),
            registry: self.registry.clone(),
            send_limiter: self.send_limiter.clone(),
            drain: self.drain.clone(),
            tasks: Arc::clone(&self.tasks),
            close_metrics: Arc::clone(&self.close_metrics),
            poll_metrics: Arc::clone(&self.poll_metrics),
            hook: self.hook.clone(),
            require_whole_author_parked: self.require_whole_author_parked,
            #[cfg(test)]
            before_admit_hook: self.before_admit_hook.clone(),
            #[cfg(test)]
            replace_hook: self.replace_hook.clone(),
            #[cfg(test)]
            write_probe: self.write_probe.clone(),
        }
    }
}

impl<M, S, R, W> WsState<M, S, R, W>
where
    M: MessageSender,
    S: EventSyncer,
    R: ReceiptWriter,
    W: WakeBus + 'static,
{
    /// Builds WebSocket upgrade state sharing the server's `ConnectionRegistry` and shutdown token.
    pub fn new(
        messaging: Arc<M>,
        sync: Arc<S>,
        receipts: Arc<R>,
        wake_bus: Arc<W>,
        registry: ConnectionRegistry,
        drain: CancellationToken,
    ) -> Self {
        Self {
            messaging,
            sync,
            receipts,
            wake_bus,
            registry,
            send_limiter: SendLimiter::default(),
            drain,
            tasks: Arc::new(Mutex::new(JoinSet::new())),
            close_metrics: Arc::new(InMemoryCloseMetrics::default()),
            poll_metrics: Arc::new(NoopSafetyPollMetrics),
            hook: None,
            require_whole_author_parked: false,
            #[cfg(test)]
            before_admit_hook: None,
            #[cfg(test)]
            replace_hook: None,
            #[cfg(test)]
            write_probe: None,
        }
    }

    /// Requires clients to understand whole-author parked events.
    pub fn with_deletion_gate(mut self, required: bool) -> Self {
        self.require_whole_author_parked = required;
        self
    }

    /// Replaces the process-wide `message.send` limiter, e.g. with one on a test clock (`SEC-020`).
    pub fn with_send_limiter(mut self, send_limiter: SendLimiter) -> Self {
        self.send_limiter = send_limiter;
        self
    }

    /// Wires an internal [`WsCloseMetrics`] sink for WebSocket closure counts and durations (`ADR-052`).
    pub fn with_close_metrics(mut self, close_metrics: Arc<dyn WsCloseMetrics>) -> Self {
        self.close_metrics = close_metrics;
        self
    }

    /// Wires the aggregate safety poll counter.
    pub fn with_safety_poll_metrics(mut self, metrics: Arc<dyn SafetyPollMetrics>) -> Self {
        self.poll_metrics = metrics;
        self
    }

    /// Installs a test seam awaited at each [`UpgradeStage`] of every upgrade.
    pub fn with_upgrade_hook(mut self, hook: UpgradeHook) -> Self {
        self.hook = Some(hook);
        self
    }

    /// Installs a test seam awaited at each [`super::connection::ReplaceStage`] of replacement close-commit.
    #[cfg(test)]
    pub(super) fn with_replace_hook(mut self, hook: ReplaceHook) -> Self {
        self.replace_hook = Some(hook);
        self
    }

    #[cfg(test)]
    pub(super) fn with_before_admit_hook(mut self, hook: BeforeAdmitHook) -> Self {
        self.before_admit_hook = Some(hook);
        self
    }

    #[cfg(test)]
    pub(super) fn with_write_probe(mut self, probe: WriteBlockProbe) -> Self {
        self.write_probe = Some(probe);
        self
    }

    async fn pause_at(&self, stage: UpgradeStage) {
        if let Some(hook) = &self.hook {
            hook(stage).await;
        }
    }

    /// Signals all live WebSocket connections to drain (`4010`) and awaits tracked
    /// connection actor, upgrade, and socket-owner tasks (`BE-031`, `BE-034`, `ADR-052`).
    pub async fn shutdown(&self) {
        self.drain.cancel();
        loop {
            let mut tasks = {
                let mut guard = self
                    .tasks
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                std::mem::take(&mut *guard)
            };
            if tasks.is_empty() {
                break;
            }
            while let Some(res) = tasks.join_next().await {
                log_task_exit(res);
            }
        }
    }

    fn admit_upgrade<P: AuthPorts, Sock: WsSocket>(
        &self,
        caller: AccessClaims,
        family: SessionFamily,
        pending: PendingConnection,
        auth: Arc<AuthService<P>>,
        socket_rx: oneshot::Receiver<Sock>,
    ) -> bool {
        let mut guard = self
            .tasks
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if self.drain.is_cancelled() {
            drop(guard);
            drop(pending);
            return false;
        }
        while let Some(res) = guard.try_join_next() {
            log_task_exit(res);
        }
        let ws = self.clone();
        guard.spawn(async move {
            ws.serve_socket_with(caller, family, pending, auth, socket_rx)
                .await;
            Ok(())
        });
        true
    }

    async fn serve_socket_with<P: AuthPorts, Sock: WsSocket>(
        &self,
        caller: AccessClaims,
        family: SessionFamily,
        pending: PendingConnection,
        auth: Arc<AuthService<P>>,
        socket_rx: oneshot::Receiver<Sock>,
    ) {
        let mut deadline_rx = pending.handle().subscribe_close_deadline();
        if self.drain.is_cancelled() {
            pending.handle().trigger_close_deadline();
        }
        let mut active_deadline = deadline_rx.borrow_and_update().map(|(_, d)| d);
        let ready = async {
            let socket = socket_rx.await.ok()?;
            self.pause_at(UpgradeStage::Upgraded).await;
            Some(socket)
        };
        tokio::pin!(ready);

        enum UpgradeWait<Sock> {
            Ready(Sock),
            Aborted,
            Expired,
        }

        let outcome = loop {
            tokio::select! {
                biased;
                _ = self.drain.cancelled(), if active_deadline.is_none() => {
                    let (_, deadline) = pending.handle().trigger_close_deadline();
                    active_deadline = Some(deadline);
                }
                changed = deadline_rx.changed(), if active_deadline.is_none() => {
                    if changed.is_ok() {
                        active_deadline = deadline_rx.borrow_and_update().map(|(_, d)| d);
                    } else {
                        break UpgradeWait::Aborted;
                    }
                }
                _ = async {
                    match active_deadline {
                        Some(deadline) => sleep_until(deadline).await,
                        None => std::future::pending::<()>().await,
                    }
                } => {
                    break UpgradeWait::Expired;
                }
                res = &mut ready => {
                    break match res {
                        Some(socket) => UpgradeWait::Ready(socket),
                        None => UpgradeWait::Aborted,
                    };
                }
            }
        };

        let socket = match outcome {
            UpgradeWait::Ready(socket) => socket,
            UpgradeWait::Aborted => {
                drop(pending);
                return;
            }
            UpgradeWait::Expired => {
                let reason = if pending.handle().revoke.is_cancelled() {
                    CloseReason::SessionRevoked
                } else if self.drain.is_cancelled() {
                    CloseReason::ServerDraining
                } else {
                    CloseReason::PeerClosed
                };
                let started_at = deadline_rx
                    .borrow_and_update()
                    .map(|(s, _)| s)
                    .unwrap_or_else(Instant::now);
                drop(pending);
                self.close_metrics.record_close(
                    reason,
                    CloseOutcome::DeadlineExpired,
                    Instant::now().saturating_duration_since(started_at),
                );
                return;
            }
        };

        let identity = pending.identity();
        tracing::info!(
            user_id = %identity.user_id,
            device_id = %identity.device_id,
            session_id = %identity.session_id,
            "websocket connected"
        );
        self.spawn_socket_tasks(caller, family, pending, auth, socket);
    }

    fn spawn_socket_tasks<P: AuthPorts, Sock: WsSocket>(
        &self,
        caller: AccessClaims,
        family: SessionFamily,
        pending: PendingConnection,
        auth: Arc<AuthService<P>>,
        socket: Sock,
    ) {
        let identity = pending.identity();
        let (in_tx, in_rx) = mpsc::channel(INBOUND_CHANNEL_CAPACITY);
        let (out_tx, out_rx) = mpsc::channel::<Message>(OUTBOUND_CHANNEL_CAPACITY);
        let (close_cmd_tx, close_cmd_rx) = oneshot::channel::<CloseCommand>();
        let handle = pending.handle().clone();
        let close_deadline_rx = handle.subscribe_close_deadline();
        let mut guard = self
            .tasks
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        while let Some(res) = guard.try_join_next() {
            log_task_exit(res);
        }
        let messaging = Arc::clone(&self.messaging);
        let sync = Arc::clone(&self.sync);
        let receipts = Arc::clone(&self.receipts);
        let wake_bus = Arc::clone(&self.wake_bus);
        let send_limiter = self.send_limiter.clone();
        let poll_metrics = Arc::clone(&self.poll_metrics);
        let require_whole_author_parked = self.require_whole_author_parked;
        let sink = AxumSink {
            frames: out_tx,
            close_cmd: Some(close_cmd_tx),
            #[cfg(test)]
            write_probe: self.write_probe.clone(),
        };
        let make_handler = move |handle| {
            super::authentication::AuthenticatedHandler::new(
                WsHandler::new(
                    identity,
                    messaging,
                    sync,
                    receipts,
                    wake_bus,
                    send_limiter,
                    handle,
                )
                .with_poll_metrics(poll_metrics)
                .with_deletion_gate(require_whole_author_parked),
                auth,
                caller,
                family,
                super::authentication::REFRESH_GRACE,
            )
        };
        #[cfg(test)]
        spawn_reserved_with_hook(
            &mut guard,
            pending,
            AxumSource(in_rx),
            sink,
            make_handler,
            self.drain.clone(),
            Arc::clone(&self.close_metrics),
            self.replace_hook.clone(),
        );
        #[cfg(not(test))]
        spawn_reserved(
            &mut guard,
            pending,
            AxumSource(in_rx),
            sink,
            make_handler,
            self.drain.clone(),
            Arc::clone(&self.close_metrics),
        );
        guard.spawn(run_socket_owner(
            socket,
            handle,
            in_tx,
            out_rx,
            close_cmd_rx,
            close_deadline_rx,
            #[cfg(test)]
            self.write_probe.clone(),
        ));
    }
}

trait WsSocket: Send + 'static {
    fn recv(&mut self) -> impl Future<Output = Option<Result<Message, axum::Error>>> + Send;
    fn send(&mut self, msg: Message) -> impl Future<Output = Result<(), axum::Error>> + Send;
}

impl WsSocket for WebSocket {
    fn recv(&mut self) -> impl Future<Output = Option<Result<Message, axum::Error>>> + Send {
        WebSocket::recv(self)
    }

    fn send(&mut self, msg: Message) -> impl Future<Output = Result<(), axum::Error>> + Send {
        WebSocket::send(self, msg)
    }
}

fn log_task_exit(res: Result<io::Result<()>, tokio::task::JoinError>) {
    if let Err(err) = res {
        tracing::warn!(error = %err, "websocket connection task failed");
    } else if let Ok(Err(err)) = res {
        tracing::debug!(error = %err, "websocket connection ended with i/o error");
    }
}

async fn run_socket_owner<Sock: WsSocket>(
    mut socket: Sock,
    handle: ConnectionHandle,
    in_tx: mpsc::Sender<io::Result<WsFrame>>,
    mut out_rx: mpsc::Receiver<Message>,
    close_cmd_rx: oneshot::Receiver<CloseCommand>,
    mut close_deadline_rx: watch::Receiver<Option<(Instant, Instant)>>,
    #[cfg(test)] write_probe: Option<WriteBlockProbe>,
) -> io::Result<()> {
    let mut active_deadline = close_deadline_rx.borrow_and_update().map(|(_, d)| d);
    let mut held: Option<io::Result<WsFrame>> = None;
    if active_deadline.is_none() {
        loop {
            tokio::select! {
                biased;
                changed = close_deadline_rx.changed() => {
                    if changed.is_err() {
                        return Ok(());
                    }
                    active_deadline = close_deadline_rx.borrow_and_update().map(|(_, d)| d);
                    if active_deadline.is_some() {
                        break;
                    }
                }
                item = out_rx.recv() => {
                    let Some(msg) = item else {
                        return Ok(());
                    };
                    if send_data_until_close(
                        &mut socket,
                        msg,
                        &mut close_deadline_rx,
                        &mut active_deadline,
                        #[cfg(test)]
                        write_probe.as_ref(),
                    )
                    .await?
                    {
                        break;
                    }
                }
                // Two or more unread data frames in front of a Close are ordinary backpressure:
                // that Close has not been received yet, and the 60 s idle trigger bounds it.
                permit = in_tx.reserve(), if held.is_some() => {
                    let Ok(permit) = permit else {
                        break;
                    };
                    if let Some(frame) = held.take() {
                        let is_err = frame.is_err();
                        permit.send(frame);
                        if is_err {
                            return Ok(());
                        }
                    }
                }
                inbound = socket.recv(), if held.is_none() => {
                    match inbound {
                        Some(Ok(Message::Close(frame))) => {
                            handle.trigger_peer_close(frame.map(|f| f.code));
                            active_deadline =
                                close_deadline_rx.borrow_and_update().map(|(_, d)| d);
                            break;
                        }
                        Some(Ok(Message::Text(text))) => {
                            held = Some(Ok(WsFrame::Text(text.to_string())));
                        }
                        Some(Ok(Message::Ping(data) | Message::Pong(data))) => {
                            // axum/tungstenite already replies to Ping; forward as Pong to reset idle timer.
                            held = Some(Ok(WsFrame::Pong(data.to_vec())));
                        }
                        Some(Ok(Message::Binary(_))) => {
                            held = Some(Ok(WsFrame::Text(String::new())));
                        }
                        Some(Err(err)) => {
                            held = Some(Err(io::Error::other(err)));
                        }
                        None => return Ok(()),
                    }
                }
            }
        }
    }

    // Closure has started (or actor exited): stop inbound reads and discard all unsent queued items immediately.
    drop(in_tx);
    out_rx.close();
    drop(out_rx);

    let deadline =
        active_deadline.or_else(|| close_deadline_rx.borrow_and_update().map(|(_, d)| d));
    let Some(deadline) = deadline else {
        return Ok(());
    };

    let close_fut = async {
        let Ok(cmd) = close_cmd_rx.await else {
            return;
        };
        let res = send_close_command(&mut socket, cmd.preface, cmd.close).await;
        let _ = cmd.ack.send(res);
    };
    tokio::select! {
        biased;
        _ = sleep_until(deadline) => {}
        () = close_fut => {}
    }
    Ok(())
}

/// Sends one ordinary outbound message while interrupting immediately if a close trigger fires.
/// Returns `Ok(true)` when closure started (interrupting the write), `Ok(false)` when sent.
async fn send_data_until_close<Sock: WsSocket>(
    socket: &mut Sock,
    msg: Message,
    close_deadline_rx: &mut watch::Receiver<Option<(Instant, Instant)>>,
    active_deadline: &mut Option<Instant>,
    #[cfg(test)] write_probe: Option<&WriteBlockProbe>,
) -> io::Result<bool> {
    let send_fut = socket.send(msg);
    tokio::pin!(send_fut);
    let send_with_probe = std::future::poll_fn(|cx| {
        let poll = send_fut.as_mut().poll(cx);
        #[cfg(test)]
        if let Some(probe) = write_probe {
            let is_pending = poll.is_pending();
            probe
                .write_pending
                .store(is_pending, std::sync::atomic::Ordering::Release);
            if is_pending {
                probe.write_blocked.notify_one();
            }
        }
        poll
    });
    tokio::select! {
        biased;
        changed = close_deadline_rx.changed() => {
            if changed.is_ok() {
                *active_deadline = close_deadline_rx.borrow_and_update().map(|(_, d)| d);
                if active_deadline.is_some() {
                    return Ok(true);
                }
            }
            Err(io::Error::new(io::ErrorKind::BrokenPipe, "close watch closed"))
        }
        res = send_with_probe => {
            res.map(|()| false).map_err(io::Error::other)
        }
    }
}

async fn send_close_command<Sock: WsSocket>(
    socket: &mut Sock,
    preface: Option<Message>,
    close: Option<CloseFrame>,
) -> io::Result<()> {
    if let Some(preface) = preface {
        socket.send(preface).await.map_err(io::Error::other)?;
    }
    socket
        .send(Message::Close(close))
        .await
        .map_err(io::Error::other)
}

struct CloseCommand {
    preface: Option<Message>,
    close: Option<CloseFrame>,
    ack: oneshot::Sender<io::Result<()>>,
}

struct AxumSource(mpsc::Receiver<io::Result<WsFrame>>);

impl FrameSource for AxumSource {
    async fn next(&mut self) -> io::Result<Option<WsFrame>> {
        self.0.recv().await.transpose()
    }
}

struct AxumSink {
    frames: mpsc::Sender<Message>,
    close_cmd: Option<oneshot::Sender<CloseCommand>>,
    #[cfg(test)]
    write_probe: Option<WriteBlockProbe>,
}

#[cfg(test)]
impl Drop for AxumSink {
    fn drop(&mut self) {
        if let Some(probe) = &self.write_probe {
            probe.sink_closed.notify_one();
        }
    }
}

impl AxumSink {
    async fn send_close(&mut self, preface: Option<Message>, code: Option<u16>) -> io::Result<()> {
        let cmd_tx = self
            .close_cmd
            .take()
            .ok_or_else(|| io::Error::new(io::ErrorKind::BrokenPipe, "socket already closing"))?;
        let (ack_tx, ack_rx) = oneshot::channel();
        let close = code.map(|code| CloseFrame {
            code,
            reason: Utf8Bytes::default(),
        });
        cmd_tx
            .send(CloseCommand {
                preface,
                close,
                ack: ack_tx,
            })
            .map_err(|_| io::Error::new(io::ErrorKind::BrokenPipe, "socket closed"))?;
        ack_rx
            .await
            .map_err(|_| io::Error::new(io::ErrorKind::BrokenPipe, "socket closed"))?
    }
}

fn frame_to_message(frame: WsFrame) -> Option<Message> {
    match frame {
        WsFrame::Text(text) => Some(Message::Text(text.into())),
        WsFrame::Ping(data) => Some(Message::Ping(data.into())),
        WsFrame::Pong(data) => Some(Message::Pong(data.into())),
        WsFrame::Close(_) => None,
    }
}

impl FrameSink for AxumSink {
    async fn send(&mut self, frame: WsFrame) -> io::Result<()> {
        match frame {
            WsFrame::Close(code) => self.send_close(None, code).await,
            other => {
                let Some(msg) = frame_to_message(other) else {
                    return Ok(());
                };
                match self.frames.try_send(msg) {
                    Ok(()) => {
                        #[cfg(test)]
                        if let Some(probe) = &self.write_probe {
                            probe.sink_accepted.notify_one();
                        }
                        Ok(())
                    }
                    Err(mpsc::error::TrySendError::Closed(_)) => {
                        #[cfg(test)]
                        if let Some(probe) = &self.write_probe {
                            probe.sink_closed.notify_one();
                        }
                        Err(io::Error::new(io::ErrorKind::BrokenPipe, "socket closed"))
                    }
                    Err(mpsc::error::TrySendError::Full(msg)) => {
                        #[cfg(test)]
                        if let Some(probe) = &self.write_probe {
                            probe.sink_full.notify_one();
                        }
                        self.frames
                            .send(msg)
                            .await
                            .map_err(|_| io::Error::new(io::ErrorKind::BrokenPipe, "socket closed"))
                    }
                }
            }
        }
    }

    async fn close(&mut self, code: CloseCode) -> io::Result<()> {
        self.send_close(None, Some(code.as_u16())).await
    }

    async fn close_with_preface(&mut self, preface: WsFrame, code: CloseCode) -> io::Result<()> {
        self.send_close(frame_to_message(preface), Some(code.as_u16()))
            .await
    }
}

/// Returns the authenticated `GET /v1/ws` router.
pub fn router<P, M, S, R, W>(state: AppState<P>, ws: WsState<M, S, R, W>) -> Router
where
    P: AuthPorts,
    M: MessageSender,
    S: EventSyncer,
    R: ReceiptWriter,
    W: WakeBus + 'static,
{
    Router::new()
        .route(paths::WS, get(upgrade::<P, M, S, R, W>))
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

async fn upgrade<P, M, S, R, W>(
    caller: AccessClaims,
    State(state): State<AppState<P>>,
    Extension(ws_state): Extension<WsState<M, S, R, W>>,
    ws: WebSocketUpgrade,
) -> Response
where
    P: AuthPorts,
    M: MessageSender,
    S: EventSyncer,
    R: ReceiptWriter,
    W: WakeBus + 'static,
{
    if ws_state.drain.is_cancelled() {
        return ApiError::Internal.into_response();
    }
    tokio::select! {
        biased;
        _ = ws_state.drain.cancelled() => return ApiError::Internal.into_response(),
        () = ws_state.pause_at(UpgradeStage::Authenticated) => {}
    }
    // Bind the socket to its refresh-token family so in-band refreshes from rotated
    // sessions are accepted and family revocation still reaches it (ADR-017).
    let family = tokio::select! {
        biased;
        _ = ws_state.drain.cancelled() => return ApiError::Internal.into_response(),
        res = state.auth.session_family(caller.session_id) => match res {
            Ok(family) => family,
            Err(err) => return refuse(&caller, "session_family", err),
        },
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
    let recheck = tokio::select! {
        biased;
        _ = ws_state.drain.cancelled() => {
            drop(pending);
            return ApiError::Internal.into_response();
        }
        _ = pending.handle().revoke.cancelled() => {
            drop(pending);
            return refuse(&caller, "session_recheck", AuthServiceError::Unauthorized);
        }
        res = state.auth.session_active(caller.session_id) => res,
    };
    if let Err(err) = recheck {
        drop(pending);
        return refuse(&caller, "session_recheck", err);
    }
    if ws_state.drain.is_cancelled() {
        drop(pending);
        return ApiError::Internal.into_response();
    }
    if pending.handle().revoke.is_cancelled() {
        drop(pending);
        return refuse(&caller, "session_recheck", AuthServiceError::Unauthorized);
    }
    #[cfg(test)]
    if let Some(hook) = &ws_state.before_admit_hook {
        hook().await;
    }
    let (socket_tx, socket_rx) = oneshot::channel();
    if !ws_state.admit_upgrade(caller, family, pending, state.auth, socket_rx) {
        return ApiError::Internal.into_response();
    }
    ws.max_frame_size(MAX_FRAME_BYTES)
        .max_message_size(MAX_FRAME_BYTES)
        .on_upgrade(move |socket| async move {
            let _ = socket_tx.send(socket);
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
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use crate::transport::ws::test_wait::Bounded as _;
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
            receipts::{AckOutcome, ReadOutcome, ReceiptsError},
            sync::{EventPage, SyncError},
            uow::StorageError,
            users::UserService,
        },
        transport::http::error::ApiError,
    };
    use axum::{extract::FromRequestParts, http::Request};
    use relay_domain::{
        ConversationId, DeviceId, EventSeq, SequenceNumber, SessionId, SystemClock, UserId,
        UuidV7Generator,
    };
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

    struct UnusedReceipts;
    impl ReceiptWriter for UnusedReceipts {
        async fn ack_cursor(
            &self,
            _: UserId,
            _: DeviceId,
            _: EventSeq,
        ) -> Result<AckOutcome, ReceiptsError> {
            Err(ReceiptsError::Storage(StorageError))
        }

        async fn mark_read(
            &self,
            _: UserId,
            _: DeviceId,
            _: ConversationId,
            _: SequenceNumber,
        ) -> Result<ReadOutcome, ReceiptsError> {
            Err(ReceiptsError::Storage(StorageError))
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
            async fn catch_up(&mut self) -> io::Result<()> {
                Ok(())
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
            Arc::new(UnusedReceipts),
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
            Arc::new(UnusedReceipts),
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
            Arc::new(UnusedReceipts),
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

        async fn is_active_until(
            &self,
            id: SessionId,
            now: OffsetDateTime,
            access_expires_at: OffsetDateTime,
        ) -> Result<bool, AuthError> {
            let started = std::time::Instant::now();
            let active = <Self as SessionRepository<TxFake>>::is_active(self, id, now).await?;
            let now =
                now + time::Duration::try_from(started.elapsed()).unwrap_or(time::Duration::MAX);
            Ok(active && now - access_expires_at <= crate::modules::auth::ACCESS_TOKEN_LEEWAY)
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

    struct FakeSocket {
        block_data: bool,
        block_close: bool,
        data_entered: Option<oneshot::Sender<()>>,
        close_entered: Option<oneshot::Sender<()>>,
        sent: Arc<Mutex<Vec<Message>>>,
        dropped: Option<oneshot::Sender<()>>,
    }

    impl Drop for FakeSocket {
        fn drop(&mut self) {
            if let Some(tx) = self.dropped.take() {
                let _ = tx.send(());
            }
        }
    }

    impl WsSocket for FakeSocket {
        async fn recv(&mut self) -> Option<Result<Message, axum::Error>> {
            std::future::pending().await
        }

        async fn send(&mut self, msg: Message) -> Result<(), axum::Error> {
            if matches!(msg, Message::Close(_)) {
                if let Some(tx) = self.close_entered.take() {
                    let _ = tx.send(());
                }
                if self.block_close {
                    std::future::pending::<()>().await;
                }
            } else {
                if let Some(tx) = self.data_entered.take() {
                    let _ = tx.send(());
                }
                if self.block_data {
                    std::future::pending::<()>().await;
                }
            }
            self.sent.lock().unwrap().push(msg);
            Ok(())
        }
    }

    #[tokio::test(start_paused = true)]
    async fn socket_owner_interrupts_blocked_write_discards_queued_items_and_drops_socket_at_deadline()
     {
        let (state, _keys, claims, _sessions) = refresh_state();
        let metrics = Arc::new(InMemoryCloseMetrics::default());
        let registry = ConnectionRegistry::default();
        let drain = CancellationToken::new();
        let ws_state = WsState::new(
            Arc::new(UnusedSender),
            Arc::new(UnusedSyncer),
            Arc::new(UnusedReceipts),
            Arc::new(InProcessWakeBus::default()),
            registry.clone(),
            drain,
        )
        .with_close_metrics(Arc::clone(&metrics) as Arc<dyn WsCloseMetrics>);

        let (data_tx, data_rx) = oneshot::channel();
        let (close_tx, close_rx) = oneshot::channel();
        let (dropped_tx, mut dropped_rx) = oneshot::channel();
        let sent = Arc::new(Mutex::new(Vec::new()));
        let pending = registry.reserve(ConnectionIdentity {
            user_id: claims.user_id,
            device_id: claims.device_id,
            session_id: claims.session_id,
            family: Some(FAMILY),
        });
        ws_state.spawn_socket_tasks(
            claims.clone(),
            FAMILY,
            pending,
            Arc::clone(&state.auth),
            FakeSocket {
                block_data: true,
                block_close: true,
                data_entered: Some(data_tx),
                close_entered: Some(close_tx),
                sent: Arc::clone(&sent),
                dropped: Some(dropped_tx),
            },
        );

        for n in 0..5 {
            registry.send_to_user(claims.user_id, WsFrame::Text(format!("msg-{n}")));
        }
        data_rx.bounded().await.unwrap();

        registry.revoke_session(claims.session_id);
        close_rx.bounded().await.unwrap();
        assert!(sent.lock().unwrap().is_empty());

        tokio::time::advance(super::super::CLOSE_TIMEOUT - std::time::Duration::from_millis(1))
            .await;
        tokio::task::yield_now().await;
        assert!(dropped_rx.try_recv().is_err());

        tokio::time::advance(std::time::Duration::from_millis(1)).await;
        dropped_rx.bounded().await.unwrap();
        ws_state.shutdown().bounded().await;
        assert!(sent.lock().unwrap().is_empty());
        assert!(registry.is_empty());
        assert_eq!(
            metrics.deadline_expiries(super::super::CloseReason::SessionRevoked),
            1
        );
    }

    #[tokio::test(start_paused = true)]
    async fn drain_awaits_both_actor_and_blocked_socket_owner() {
        let (state, _keys, claims, _sessions) = refresh_state();
        let metrics = Arc::new(InMemoryCloseMetrics::default());
        let registry = ConnectionRegistry::default();
        let drain = CancellationToken::new();
        let ws_state = WsState::new(
            Arc::new(UnusedSender),
            Arc::new(UnusedSyncer),
            Arc::new(UnusedReceipts),
            Arc::new(InProcessWakeBus::default()),
            registry.clone(),
            drain,
        )
        .with_close_metrics(Arc::clone(&metrics) as Arc<dyn WsCloseMetrics>);

        let (close_tx, close_rx) = oneshot::channel();
        let (dropped_tx, mut dropped_rx) = oneshot::channel();
        let sent = Arc::new(Mutex::new(Vec::new()));
        let pending = registry.reserve(ConnectionIdentity {
            user_id: claims.user_id,
            device_id: claims.device_id,
            session_id: claims.session_id,
            family: Some(FAMILY),
        });
        ws_state.spawn_socket_tasks(
            claims,
            FAMILY,
            pending,
            Arc::clone(&state.auth),
            FakeSocket {
                block_data: false,
                block_close: true,
                data_entered: None,
                close_entered: Some(close_tx),
                sent,
                dropped: Some(dropped_tx),
            },
        );
        assert_eq!(ws_state.tasks.lock().unwrap().len(), 2);

        let shutdown = ws_state.shutdown();
        tokio::pin!(shutdown);
        assert!(futures_util::poll!(&mut shutdown).is_pending());
        close_rx.bounded().await.unwrap();

        tokio::time::advance(super::super::CLOSE_TIMEOUT - std::time::Duration::from_millis(1))
            .await;
        assert!(futures_util::poll!(&mut shutdown).is_pending());
        assert!(dropped_rx.try_recv().is_err());

        tokio::time::advance(std::time::Duration::from_millis(1)).await;
        shutdown.bounded().await;
        dropped_rx.bounded().await.unwrap();
        assert!(ws_state.tasks.lock().unwrap().is_empty());
        assert!(registry.is_empty());
        assert_eq!(
            metrics.deadline_expiries(super::super::CloseReason::ServerDraining),
            1
        );
    }

    #[tokio::test(start_paused = true)]
    async fn socket_owner_delivers_close_code_to_writable_peer_after_interrupted_write() {
        let (state, _keys, claims, _sessions) = refresh_state();
        let metrics = Arc::new(InMemoryCloseMetrics::default());
        let registry = ConnectionRegistry::default();
        let drain = CancellationToken::new();
        let ws_state = WsState::new(
            Arc::new(UnusedSender),
            Arc::new(UnusedSyncer),
            Arc::new(UnusedReceipts),
            Arc::new(InProcessWakeBus::default()),
            registry.clone(),
            drain,
        )
        .with_close_metrics(Arc::clone(&metrics) as Arc<dyn WsCloseMetrics>);

        let (data_tx, data_rx) = oneshot::channel();
        let (dropped_tx, dropped_rx) = oneshot::channel();
        let sent = Arc::new(Mutex::new(Vec::new()));
        let pending = registry.reserve(ConnectionIdentity {
            user_id: claims.user_id,
            device_id: claims.device_id,
            session_id: claims.session_id,
            family: Some(FAMILY),
        });
        ws_state.spawn_socket_tasks(
            claims.clone(),
            FAMILY,
            pending,
            Arc::clone(&state.auth),
            FakeSocket {
                block_data: true,
                block_close: false,
                data_entered: Some(data_tx),
                close_entered: None,
                sent: Arc::clone(&sent),
                dropped: Some(dropped_tx),
            },
        );

        for n in 0..5 {
            registry.send_to_user(claims.user_id, WsFrame::Text(format!("msg-{n}")));
        }
        data_rx.bounded().await.unwrap();

        registry.revoke_session(claims.session_id);
        dropped_rx.bounded().await.unwrap();
        ws_state.shutdown().bounded().await;
        let sent = sent.lock().unwrap();
        assert_eq!(sent.len(), 1);
        assert!(matches!(sent[0], Message::Close(Some(ref f)) if f.code == 4002));
        assert_eq!(
            metrics.attempts(
                super::super::CloseReason::SessionRevoked,
                super::super::CloseOutcome::Completed
            ),
            1
        );
    }

    async fn await_registration(registry: &ConnectionRegistry) {
        tokio::time::timeout(std::time::Duration::from_secs(10), async {
            while registry.is_empty() {
                tokio::task::yield_now().await;
            }
        })
        .await
        .expect("the upgraded connection never registered within 10s");
    }

    /// Reaps finished tasks (the upgrade task exits once it has spawned its two successors),
    /// then requires that the connection actor and the socket owner are both still tracked.
    fn assert_actor_and_socket_owner_tracked(tasks: &Mutex<JoinSet<io::Result<()>>>) {
        let mut tasks = tasks.lock().unwrap();
        while let Some(res) = tasks.try_join_next() {
            res.unwrap().unwrap();
        }
        assert_eq!(
            tasks.len(),
            2,
            "actor and socket owner must both be tracked"
        );
    }

    #[tokio::test]
    async fn real_websocket_drain_awaits_socket_owner_and_delivers_4010() {
        use futures_util::StreamExt;
        use tokio_tungstenite::tungstenite::client::IntoClientRequest;

        let (state, keys, claims, _sessions) = refresh_state();
        let token = keys.issue(&claims).unwrap();
        let metrics = Arc::new(InMemoryCloseMetrics::default());
        let registry = ConnectionRegistry::default();
        let ws_state = WsState::new(
            Arc::new(UnusedSender),
            Arc::new(UnusedSyncer),
            Arc::new(UnusedReceipts),
            Arc::new(InProcessWakeBus::default()),
            registry.clone(),
            CancellationToken::new(),
        )
        .with_close_metrics(Arc::clone(&metrics) as Arc<dyn WsCloseMetrics>);

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("ws://{}{}", listener.local_addr().unwrap(), paths::WS);
        let stop = CancellationToken::new();
        let server = tokio::spawn(crate::transport::http::serve(
            listener,
            router(state, ws_state.clone()),
            stop.clone(),
        ));

        let mut request = url.into_client_request().unwrap();
        request.headers_mut().insert(
            axum::http::header::AUTHORIZATION,
            format!("Bearer {token}").parse().unwrap(),
        );
        let (mut socket, _) = tokio_tungstenite::connect_async(request)
            .bounded()
            .await
            .unwrap();
        await_registration(&registry).await;
        assert_actor_and_socket_owner_tracked(&ws_state.tasks);

        ws_state.shutdown().bounded().await;
        assert!(ws_state.tasks.lock().unwrap().is_empty());
        assert!(registry.is_empty());
        let close = loop {
            match socket.next().bounded().await.unwrap().unwrap() {
                tokio_tungstenite::tungstenite::Message::Close(Some(frame)) => {
                    break u16::from(frame.code);
                }
                _ => continue,
            }
        };
        assert_eq!(close, 4010);
        assert_eq!(
            metrics.attempts(
                super::super::CloseReason::ServerDraining,
                super::super::CloseOutcome::Completed
            ),
            1
        );
        stop.cancel();
        server.bounded().await.unwrap().unwrap();
    }

    #[tokio::test]
    async fn serve_socket_m3_replacement_and_revocation_races() {
        use super::super::connection::ReplaceStage;
        use futures_util::StreamExt;
        use std::collections::VecDeque;
        use tokio_tungstenite::tungstenite::{Message as TungMsg, client::IntoClientRequest};

        struct Armed {
            stage: ReplaceStage,
            reached: oneshot::Sender<()>,
            release: oneshot::Receiver<()>,
        }
        #[derive(Default)]
        struct Barrier {
            armed: Mutex<VecDeque<Armed>>,
        }
        impl Barrier {
            fn hook(self: &Arc<Self>) -> ReplaceHook {
                let this = Arc::clone(self);
                Arc::new(move |stage| {
                    let held = {
                        let mut queue = this.armed.lock().unwrap();
                        let idx = queue.iter().position(|item| item.stage == stage);
                        idx.and_then(|i| queue.remove(i))
                    };
                    Box::pin(async move {
                        if let Some(held) = held {
                            let _ = held.reached.send(());
                            let _ = held.release.await;
                        }
                    })
                })
            }
            fn arm(&self, stage: ReplaceStage) -> (oneshot::Receiver<()>, oneshot::Sender<()>) {
                let (reached_tx, reached_rx) = oneshot::channel();
                let (release_tx, release_rx) = oneshot::channel();
                self.armed.lock().unwrap().push_back(Armed {
                    stage,
                    reached: reached_tx,
                    release: release_rx,
                });
                (reached_rx, release_tx)
            }
        }

        let (state, keys, base_claims, _sessions) = refresh_state();
        let barrier = Arc::new(Barrier::default());
        let registry = ConnectionRegistry::default();
        let ws_state = WsState::new(
            Arc::new(UnusedSender),
            Arc::new(UnusedSyncer),
            Arc::new(UnusedReceipts),
            Arc::new(InProcessWakeBus::default()),
            registry.clone(),
            CancellationToken::new(),
        )
        .with_replace_hook(barrier.hook());

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("ws://{}{}", listener.local_addr().unwrap(), paths::WS);
        let stop = CancellationToken::new();
        let server = tokio::spawn(crate::transport::http::serve(
            listener,
            router(state, ws_state.clone()),
            stop.clone(),
        ));

        let connect_session = |session_u128: u128| {
            let mut c = base_claims.clone();
            c.session_id = SessionId(Uuid::from_u128(session_u128));
            let tok = keys.issue(&c).unwrap();
            let url = url.clone();
            async move {
                let mut req = url.into_client_request().unwrap();
                req.headers_mut().insert(
                    axum::http::header::AUTHORIZATION,
                    format!("Bearer {tok}").parse().unwrap(),
                );
                let (sock, _) = tokio_tungstenite::connect_async(req)
                    .bounded()
                    .await
                    .unwrap();
                sock
            }
        };
        async fn next_close(
            sock: &mut tokio_tungstenite::WebSocketStream<
                tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>,
            >,
        ) -> u16 {
            loop {
                match sock.next().bounded().await.unwrap().unwrap() {
                    TungMsg::Close(Some(f)) => return u16::from(f.code),
                    _ => continue,
                }
            }
        }

        // Case 1: replace then revoke before commit -> 4002.
        let mut sock_a = connect_session(3).bounded().await;
        let (reached, release) = barrier.arm(ReplaceStage::BeforeCommit);
        let mut sock_b = connect_session(4).bounded().await;
        reached.bounded().await.unwrap();
        registry.revoke_session(SessionId(Uuid::from_u128(3)));
        release.send(()).unwrap();
        assert_eq!(next_close(&mut sock_a).await, 4002);

        // Case 5: revoke after commit, before frame send -> 4012.
        let (reached, release) = barrier.arm(ReplaceStage::BeforeSend);
        let mut sock_c = connect_session(3).bounded().await;
        reached.bounded().await.unwrap();
        registry.revoke_session(SessionId(Uuid::from_u128(4)));
        release.send(()).unwrap();
        assert_eq!(next_close(&mut sock_b).await, 4012);

        // Case 4: chained replacement A(3) -> B(4) -> C(3) paused in BeforeCommit,
        // then device revocation closes all three with 4002.
        let (reached_1, release_1) = barrier.arm(ReplaceStage::BeforeCommit);
        let mut sock_d = connect_session(4).bounded().await;
        reached_1.bounded().await.unwrap();
        let (reached_2, release_2) = barrier.arm(ReplaceStage::BeforeCommit);
        let mut sock_e = connect_session(3).bounded().await;
        reached_2.bounded().await.unwrap();
        registry.revoke_device(base_claims.device_id);
        release_1.send(()).unwrap();
        release_2.send(()).unwrap();
        assert_eq!(next_close(&mut sock_c).await, 4002);
        assert_eq!(next_close(&mut sock_d).await, 4002);
        assert_eq!(next_close(&mut sock_e).await, 4002);

        stop.cancel();
        server.bounded().await.unwrap().unwrap();
        ws_state.shutdown().bounded().await;
    }

    async fn assert_peer_close_with_blocked_handler(queued_before_close: usize) {
        use std::sync::atomic::{AtomicBool, Ordering};

        struct DropNotifier(Option<oneshot::Sender<()>>);
        impl Drop for DropNotifier {
            fn drop(&mut self) {
                if let Some(tx) = self.0.take() {
                    let _ = tx.send(());
                }
            }
        }

        struct BlockingSender {
            entered: Mutex<Option<oneshot::Sender<()>>>,
            dropped: Mutex<Option<oneshot::Sender<()>>>,
        }

        impl MessageSender for BlockingSender {
            async fn send(
                &self,
                _: UserId,
                _: DeviceId,
                _: SendCommand,
            ) -> Result<SendOutcome, MessagingError> {
                if let Some(tx) = self.entered.lock().unwrap().take() {
                    let _ = tx.send(());
                }
                let _guard = DropNotifier(self.dropped.lock().unwrap().take());
                std::future::pending().await
            }
        }

        struct PeerCloseSocket {
            step: usize,
            queued_before_close: usize,
            handler_entered: Option<oneshot::Receiver<()>>,
            read_after_close: Arc<AtomicBool>,
            block_close: bool,
            sent: Arc<Mutex<Vec<Message>>>,
            dropped: Option<oneshot::Sender<()>>,
            close_code: u16,
        }

        impl Drop for PeerCloseSocket {
            fn drop(&mut self) {
                if let Some(tx) = self.dropped.take() {
                    let _ = tx.send(());
                }
            }
        }

        impl WsSocket for PeerCloseSocket {
            async fn recv(&mut self) -> Option<Result<Message, axum::Error>> {
                let text_frame = || {
                    let msg = serde_json::json!({
                        "version": 1,
                        "type": "message.send",
                        "request_id": "00000000-0000-7000-8000-000000000001",
                        "payload": {
                            "client_message_id": "00000000-0000-7000-8000-000000000002",
                            "conversation_id": "00000000-0000-7000-8000-000000000003",
                            "content_type": "text/plain",
                            "body": "blocked"
                        }
                    })
                    .to_string();
                    Some(Ok(Message::Text(msg.into())))
                };
                if self.step == 0 {
                    self.step = 1;
                    return text_frame();
                }
                if let Some(rx) = self.handler_entered.take() {
                    let _ = rx.await;
                }
                if self.step <= self.queued_before_close {
                    self.step += 1;
                    return text_frame();
                }
                if self.step == self.queued_before_close + 1 {
                    self.step += 1;
                    return Some(Ok(Message::Close(Some(CloseFrame {
                        code: self.close_code,
                        reason: Utf8Bytes::default(),
                    }))));
                }
                self.read_after_close.store(true, Ordering::SeqCst);
                std::future::pending().await
            }

            async fn send(&mut self, msg: Message) -> Result<(), axum::Error> {
                if matches!(msg, Message::Close(_)) && self.block_close {
                    std::future::pending::<()>().await;
                }
                self.sent.lock().unwrap().push(msg);
                Ok(())
            }
        }

        for block_close in [false, true] {
            let (state, _keys, claims, _sessions) = refresh_state();
            let (entered_tx, entered_rx) = oneshot::channel();
            let (handler_dropped_tx, handler_dropped_rx) = oneshot::channel();
            let (socket_dropped_tx, mut socket_dropped_rx) = oneshot::channel();
            let metrics = Arc::new(InMemoryCloseMetrics::default());
            let registry = ConnectionRegistry::default();
            let ws_state = WsState::new(
                Arc::new(BlockingSender {
                    entered: Mutex::new(Some(entered_tx)),
                    dropped: Mutex::new(Some(handler_dropped_tx)),
                }),
                Arc::new(UnusedSyncer),
                Arc::new(UnusedReceipts),
                Arc::new(InProcessWakeBus::default()),
                registry.clone(),
                CancellationToken::new(),
            )
            .with_close_metrics(Arc::clone(&metrics) as Arc<dyn WsCloseMetrics>);

            let read_after_close = Arc::new(AtomicBool::new(false));
            let sent = Arc::new(Mutex::new(Vec::new()));
            let pending = registry.reserve(ConnectionIdentity {
                user_id: claims.user_id,
                device_id: claims.device_id,
                session_id: claims.session_id,
                family: Some(FAMILY),
            });
            ws_state.spawn_socket_tasks(
                claims,
                FAMILY,
                pending,
                Arc::clone(&state.auth),
                PeerCloseSocket {
                    step: 0,
                    queued_before_close,
                    handler_entered: Some(entered_rx),
                    read_after_close: Arc::clone(&read_after_close),
                    block_close,
                    sent: Arc::clone(&sent),
                    dropped: Some(socket_dropped_tx),
                    close_code: 1001,
                },
            );

            // Wait for the handler to be dropped (interrupted by immediate peer-close signal).
            tokio::time::timeout(std::time::Duration::from_millis(50), handler_dropped_rx)
                .await
                .expect("handler must be interrupted immediately on peer close")
                .unwrap();
            assert!(!read_after_close.load(Ordering::SeqCst));

            if block_close {
                tokio::time::advance(
                    super::super::CLOSE_TIMEOUT - std::time::Duration::from_millis(1),
                )
                .await;
                tokio::task::yield_now().await;
                assert!(socket_dropped_rx.try_recv().is_err());

                tokio::time::advance(std::time::Duration::from_millis(1)).await;
                tokio::task::yield_now().await;
                socket_dropped_rx
                    .try_recv()
                    .expect("socket must be dropped at 2s deadline");
                ws_state.shutdown().bounded().await;
                assert!(registry.is_empty());
                assert_eq!(
                    metrics.deadline_expiries(super::super::CloseReason::PeerClosed),
                    1
                );
            } else {
                tokio::time::timeout(std::time::Duration::from_millis(50), socket_dropped_rx)
                    .await
                    .expect("writable peer close must finish immediately")
                    .unwrap();
                ws_state.shutdown().bounded().await;
                assert!(registry.is_empty());
                let sent = sent.lock().unwrap();
                assert_eq!(sent.len(), 1);
                assert!(matches!(sent[0], Message::Close(Some(ref f)) if f.code == 1001));
                assert_eq!(
                    metrics.attempts(
                        super::super::CloseReason::PeerClosed,
                        super::super::CloseOutcome::Completed
                    ),
                    1
                );
            }
            assert!(!read_after_close.load(Ordering::SeqCst));
        }
    }

    #[tokio::test(start_paused = true)]
    async fn peer_close_interrupts_blocked_handler_stops_reading_and_unregisters_within_deadline() {
        assert_peer_close_with_blocked_handler(0).await;
    }

    #[tokio::test(start_paused = true)]
    async fn peer_close_behind_full_inbound_queue_unregisters_within_deadline() {
        assert_peer_close_with_blocked_handler(INBOUND_CHANNEL_CAPACITY).await;
    }

    #[tokio::test]
    async fn upgrade_drops_reservation_and_refuses_on_revocation_or_drain_while_session_active_blocks()
     {
        use pasetors::{
            keys::{AsymmetricKeyPair, Generate},
            version4::V4,
        };
        use std::sync::atomic::{AtomicUsize, Ordering};
        use tokio_tungstenite::tungstenite::{Error as WsError, client::IntoClientRequest};

        struct BlockingRecheckSessions {
            calls: AtomicUsize,
            recheck_entered: Arc<tokio::sync::Notify>,
        }

        impl SessionRepository<TxFake> for Arc<BlockingRecheckSessions> {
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
            async fn revoke_session(
                &self,
                _: SessionId,
                _: OffsetDateTime,
            ) -> Result<(), AuthError> {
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
                let n = self.calls.fetch_add(1, Ordering::SeqCst);
                if n == 0 {
                    Ok(true)
                } else {
                    self.recheck_entered.notify_one();
                    std::future::pending().await
                }
            }

            async fn is_active_until(
                &self,
                id: SessionId,
                now: OffsetDateTime,
                access_expires_at: OffsetDateTime,
            ) -> Result<bool, AuthError> {
                let started = std::time::Instant::now();
                let active = <Self as SessionRepository<TxFake>>::is_active(self, id, now).await?;
                let now = now
                    + time::Duration::try_from(started.elapsed()).unwrap_or(time::Duration::MAX);
                Ok(active && now - access_expires_at <= crate::modules::auth::ACCESS_TOKEN_LEEWAY)
            }
            async fn family_of(&self, _: SessionId) -> Result<Option<SessionFamily>, AuthError> {
                Ok(Some(FAMILY))
            }
        }

        struct RecheckPorts {
            fake: Fake,
            users: UserService<Fake, TxFake>,
            devices: DeviceService<Fake, Fake, Fake, SystemClock, UuidV7Generator>,
            sessions: Arc<BlockingRecheckSessions>,
            email: RecordingEmailSender,
        }

        impl AuthPorts for RecheckPorts {
            type Uow = Fake;
            type Users = Fake;
            type Devices = Fake;
            type Revoker = Fake;
            type Sessions = Arc<BlockingRecheckSessions>;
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
            fn sessions(&self) -> &Arc<BlockingRecheckSessions> {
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

        for by_drain in [false, true] {
            let fake = Fake::default();
            let recheck_entered = Arc::new(tokio::sync::Notify::new());
            let sessions = Arc::new(BlockingRecheckSessions {
                calls: AtomicUsize::new(0),
                recheck_entered: Arc::clone(&recheck_entered),
            });
            let ports = RecheckPorts {
                users: UserService::new(fake.clone()),
                devices: DeviceService::new(
                    fake.clone(),
                    fake.clone(),
                    fake.clone(),
                    SystemClock,
                    UuidV7Generator,
                ),
                sessions,
                fake,
                email: RecordingEmailSender::default(),
            };
            let pair = AsymmetricKeyPair::<V4>::generate().unwrap();
            let verifier =
                TokenKeyring::new("test".into(), vec![("test".into(), pair.secret.clone())])
                    .unwrap();
            let keys =
                TokenKeyring::new("test".into(), vec![("test".into(), pair.secret)]).unwrap();
            let now = OffsetDateTime::now_utc();
            let claims = AccessClaims {
                user_id: UserId(Uuid::from_u128(1)),
                device_id: DeviceId(Uuid::from_u128(2)),
                session_id: SessionId(Uuid::from_u128(3)),
                issued_at: now,
                expires_at: now + auth::ACCESS_TOKEN_LIFETIME,
            };
            let token = keys.issue(&claims).unwrap();
            let state = AppState::new(Arc::new(AuthService::new(
                ports,
                PasswordHasherPool::new(2),
                verifier,
                "https://relay.example".into(),
            )));
            let registry = ConnectionRegistry::default();
            let ws_state = WsState::new(
                Arc::new(UnusedSender),
                Arc::new(UnusedSyncer),
                Arc::new(UnusedReceipts),
                Arc::new(InProcessWakeBus::default()),
                registry.clone(),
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

            let mut request = url.into_client_request().unwrap();
            request.headers_mut().insert(
                axum::http::header::AUTHORIZATION,
                format!("Bearer {token}").parse().unwrap(),
            );
            let connect = tokio::spawn(tokio_tungstenite::connect_async(request));

            tokio::time::timeout(
                std::time::Duration::from_secs(5),
                recheck_entered.notified(),
            )
            .await
            .expect("recheck must be reached");
            assert_eq!(registry.pending_len(), 1);

            if by_drain {
                ws_state.drain.cancel();
            } else {
                registry.revoke_session(claims.session_id);
            }

            let res = tokio::time::timeout(std::time::Duration::from_secs(5), connect)
                .await
                .expect("upgrade must fail without waiting for blocked recheck")
                .unwrap();
            assert!(
                matches!(res, Err(WsError::Http(_))),
                "expected HTTP refusal, got {res:?}"
            );
            let response = match res {
                Err(WsError::Http(response)) => Some(response),
                _ => None,
            }
            .unwrap();
            if by_drain {
                assert_eq!(response.status(), 500);
                let body: serde_json::Value =
                    serde_json::from_slice(response.body().as_deref().unwrap()).unwrap();
                assert_eq!(body["code"], "internal");
            } else {
                assert_eq!(response.status(), 401);
                let body: serde_json::Value =
                    serde_json::from_slice(response.body().as_deref().unwrap()).unwrap();
                assert_eq!(body["code"], "unauthorized");
            }
            assert_eq!(registry.pending_len(), 0);

            stop.cancel();
            server.bounded().await.unwrap().unwrap();
            ws_state.shutdown().bounded().await;
        }
    }

    #[tokio::test(start_paused = true)]
    async fn upgraded_hook_observes_close_deadline_and_drain_and_clears_pending() {
        // Subcase A: revocation while Upgraded hook stays blocked -> clears pending & drops socket at 2s.
        {
            let (state, _keys, claims, _sessions) = refresh_state();
            let metrics = Arc::new(InMemoryCloseMetrics::default());
            let registry = ConnectionRegistry::default();
            let entered = Arc::new(tokio::sync::Notify::new());
            let entered_hook = Arc::clone(&entered);
            let hook: UpgradeHook = Arc::new(move |stage| {
                let entered_hook = Arc::clone(&entered_hook);
                Box::pin(async move {
                    if stage == UpgradeStage::Upgraded {
                        entered_hook.notify_one();
                        std::future::pending::<()>().await;
                    }
                })
            });
            let ws_state = WsState::new(
                Arc::new(UnusedSender),
                Arc::new(UnusedSyncer),
                Arc::new(UnusedReceipts),
                Arc::new(InProcessWakeBus::default()),
                registry.clone(),
                CancellationToken::new(),
            )
            .with_upgrade_hook(hook)
            .with_close_metrics(Arc::clone(&metrics) as Arc<dyn WsCloseMetrics>);

            let (dropped_tx, mut dropped_rx) = oneshot::channel();
            let pending = registry.reserve(ConnectionIdentity {
                user_id: claims.user_id,
                device_id: claims.device_id,
                session_id: claims.session_id,
                family: Some(FAMILY),
            });
            let (socket_tx, socket_rx) = oneshot::channel();
            let _ = socket_tx.send(FakeSocket {
                block_data: false,
                block_close: false,
                data_entered: None,
                close_entered: None,
                sent: Arc::new(Mutex::new(Vec::new())),
                dropped: Some(dropped_tx),
            });
            let serve_task = tokio::spawn({
                let ws_state = ws_state.clone();
                let auth = Arc::clone(&state.auth);
                let claims = claims.clone();
                async move {
                    ws_state
                        .serve_socket_with(claims, FAMILY, pending, auth, socket_rx)
                        .await;
                }
            });

            entered.notified().bounded().await;
            assert_eq!(registry.pending_len(), 1);
            registry.revoke_session(claims.session_id);

            tokio::time::advance(super::super::CLOSE_TIMEOUT - std::time::Duration::from_millis(1))
                .await;
            tokio::task::yield_now().await;
            assert!(dropped_rx.try_recv().is_err());

            tokio::time::advance(std::time::Duration::from_millis(1)).await;
            tokio::task::yield_now().await;
            dropped_rx
                .try_recv()
                .expect("socket must drop at 2s deadline");
            serve_task.bounded().await.unwrap();
            assert_eq!(registry.pending_len(), 0);
            assert_eq!(
                metrics.deadline_expiries(super::super::CloseReason::SessionRevoked),
                1
            );
            ws_state.shutdown().bounded().await;
        }

        // Subcase B: drain while Upgraded hook stays blocked -> clears pending & drops socket at 2s.
        {
            let (state, _keys, claims, _sessions) = refresh_state();
            let metrics = Arc::new(InMemoryCloseMetrics::default());
            let registry = ConnectionRegistry::default();
            let entered = Arc::new(tokio::sync::Notify::new());
            let entered_hook = Arc::clone(&entered);
            let hook: UpgradeHook = Arc::new(move |stage| {
                let entered_hook = Arc::clone(&entered_hook);
                Box::pin(async move {
                    if stage == UpgradeStage::Upgraded {
                        entered_hook.notify_one();
                        std::future::pending::<()>().await;
                    }
                })
            });
            let ws_state = WsState::new(
                Arc::new(UnusedSender),
                Arc::new(UnusedSyncer),
                Arc::new(UnusedReceipts),
                Arc::new(InProcessWakeBus::default()),
                registry.clone(),
                CancellationToken::new(),
            )
            .with_upgrade_hook(hook)
            .with_close_metrics(Arc::clone(&metrics) as Arc<dyn WsCloseMetrics>);

            let (dropped_tx, mut dropped_rx) = oneshot::channel();
            let pending = registry.reserve(ConnectionIdentity {
                user_id: claims.user_id,
                device_id: claims.device_id,
                session_id: claims.session_id,
                family: Some(FAMILY),
            });
            let (socket_tx, socket_rx) = oneshot::channel();
            let _ = socket_tx.send(FakeSocket {
                block_data: false,
                block_close: false,
                data_entered: None,
                close_entered: None,
                sent: Arc::new(Mutex::new(Vec::new())),
                dropped: Some(dropped_tx),
            });
            let serve_task = tokio::spawn({
                let ws_state = ws_state.clone();
                let auth = Arc::clone(&state.auth);
                async move {
                    ws_state
                        .serve_socket_with(claims, FAMILY, pending, auth, socket_rx)
                        .await;
                }
            });

            entered.notified().bounded().await;
            assert_eq!(registry.pending_len(), 1);
            ws_state.drain.cancel();
            tokio::task::yield_now().await;

            tokio::time::advance(super::super::CLOSE_TIMEOUT - std::time::Duration::from_millis(1))
                .await;
            tokio::task::yield_now().await;
            assert!(dropped_rx.try_recv().is_err());

            tokio::time::advance(std::time::Duration::from_millis(1)).await;
            tokio::task::yield_now().await;
            dropped_rx
                .try_recv()
                .expect("socket must drop at 2s deadline on drain");
            serve_task.bounded().await.unwrap();
            assert_eq!(registry.pending_len(), 0);
            assert_eq!(
                metrics.deadline_expiries(super::super::CloseReason::ServerDraining),
                1
            );
            ws_state.shutdown().bounded().await;
        }

        // Subcase C: revocation at t=0, Upgraded hook unblocks at t=1.2s, blocked close expires at t=2.0s.
        {
            let (state, _keys, claims, _sessions) = refresh_state();
            let metrics = Arc::new(InMemoryCloseMetrics::default());
            let registry = ConnectionRegistry::default();
            let entered = Arc::new(tokio::sync::Notify::new());
            let release = Arc::new(tokio::sync::Notify::new());
            let entered_hook = Arc::clone(&entered);
            let release_hook = Arc::clone(&release);
            let hook: UpgradeHook = Arc::new(move |stage| {
                let entered_hook = Arc::clone(&entered_hook);
                let release_hook = Arc::clone(&release_hook);
                Box::pin(async move {
                    if stage == UpgradeStage::Upgraded {
                        entered_hook.notify_one();
                        release_hook.notified().await;
                    }
                })
            });
            let ws_state = WsState::new(
                Arc::new(UnusedSender),
                Arc::new(UnusedSyncer),
                Arc::new(UnusedReceipts),
                Arc::new(InProcessWakeBus::default()),
                registry.clone(),
                CancellationToken::new(),
            )
            .with_upgrade_hook(hook)
            .with_close_metrics(Arc::clone(&metrics) as Arc<dyn WsCloseMetrics>);

            let (dropped_tx, mut dropped_rx) = oneshot::channel();
            let pending = registry.reserve(ConnectionIdentity {
                user_id: claims.user_id,
                device_id: claims.device_id,
                session_id: claims.session_id,
                family: Some(FAMILY),
            });
            let (socket_tx, socket_rx) = oneshot::channel();
            let _ = socket_tx.send(FakeSocket {
                block_data: false,
                block_close: true,
                data_entered: None,
                close_entered: None,
                sent: Arc::new(Mutex::new(Vec::new())),
                dropped: Some(dropped_tx),
            });
            let serve_task = tokio::spawn({
                let ws_state = ws_state.clone();
                let auth = Arc::clone(&state.auth);
                let claims = claims.clone();
                async move {
                    ws_state
                        .serve_socket_with(claims, FAMILY, pending, auth, socket_rx)
                        .await;
                }
            });

            entered.notified().bounded().await;
            registry.revoke_session(claims.session_id);
            tokio::time::advance(std::time::Duration::from_millis(1200)).await;
            release.notify_one();
            tokio::time::timeout(std::time::Duration::from_millis(50), serve_task)
                .await
                .expect("serve_task must finish once hook releases")
                .unwrap();
            assert_eq!(registry.pending_len(), 0);

            tokio::time::advance(std::time::Duration::from_millis(799)).await;
            tokio::task::yield_now().await;
            assert!(dropped_rx.try_recv().is_err());

            tokio::time::advance(std::time::Duration::from_millis(1)).await;
            tokio::task::yield_now().await;
            dropped_rx
                .try_recv()
                .expect("blocked close must expire at shared 2s deadline");
            assert_eq!(
                metrics.deadline_expiries(super::super::CloseReason::SessionRevoked),
                1
            );
            ws_state.shutdown().bounded().await;
        }
    }

    #[tokio::test]
    async fn upgraded_hook_over_real_upgrade_clears_pending_on_revocation_and_drain() {
        use futures_util::StreamExt;
        use tokio_tungstenite::tungstenite::client::IntoClientRequest;

        for by_drain in [false, true] {
            let (state, keys, claims, _sessions) = refresh_state();
            let token = keys.issue(&claims).unwrap();
            let entered = Arc::new(tokio::sync::Notify::new());
            let entered_hook = Arc::clone(&entered);
            let hook: UpgradeHook = Arc::new(move |stage| {
                let entered_hook = Arc::clone(&entered_hook);
                Box::pin(async move {
                    if stage == UpgradeStage::Upgraded {
                        entered_hook.notify_one();
                        std::future::pending::<()>().await;
                    }
                })
            });
            let metrics = Arc::new(InMemoryCloseMetrics::default());
            let registry = ConnectionRegistry::default();
            let ws_state = WsState::new(
                Arc::new(UnusedSender),
                Arc::new(UnusedSyncer),
                Arc::new(UnusedReceipts),
                Arc::new(InProcessWakeBus::default()),
                registry.clone(),
                CancellationToken::new(),
            )
            .with_upgrade_hook(hook)
            .with_close_metrics(Arc::clone(&metrics) as Arc<dyn WsCloseMetrics>);

            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let url = format!("ws://{}{}", listener.local_addr().unwrap(), paths::WS);
            let stop = CancellationToken::new();
            let server = tokio::spawn(crate::transport::http::serve(
                listener,
                router(state, ws_state.clone()),
                stop.clone(),
            ));

            let mut request = url.into_client_request().unwrap();
            request.headers_mut().insert(
                axum::http::header::AUTHORIZATION,
                format!("Bearer {token}").parse().unwrap(),
            );
            let (mut socket, _) = tokio_tungstenite::connect_async(request)
                .bounded()
                .await
                .unwrap();

            tokio::time::timeout(std::time::Duration::from_secs(5), entered.notified())
                .await
                .expect("Upgraded hook must be entered");
            assert_eq!(registry.pending_len(), 1);

            if by_drain {
                tokio::time::timeout(std::time::Duration::from_secs(10), ws_state.shutdown())
                    .await
                    .expect("drain must bound Upgraded hook within deadline");
                assert_eq!(
                    metrics.deadline_expiries(super::super::CloseReason::ServerDraining),
                    1
                );
            } else {
                registry.revoke_session(claims.session_id);
                // Peer must see the socket dropped within the bound without calling shutdown.
                let closed = tokio::time::timeout(std::time::Duration::from_secs(10), async {
                    while let Some(Ok(_)) = socket.next().await {}
                })
                .await;
                assert!(closed.is_ok(), "revoked Upgraded hook must drop socket");
                tokio::time::timeout(std::time::Duration::from_secs(1), async {
                    loop {
                        let mut tasks = std::mem::take(&mut *ws_state.tasks.lock().unwrap());
                        if tasks.is_empty() {
                            break;
                        }
                        while let Some(res) = tasks.join_next().await {
                            res.unwrap().unwrap();
                        }
                    }
                })
                .await
                .expect("revoked upgrade task must exit");
                assert_eq!(
                    metrics.deadline_expiries(super::super::CloseReason::SessionRevoked),
                    1
                );
            }
            assert_eq!(registry.pending_len(), 0);
            assert!(ws_state.tasks.lock().unwrap().is_empty());

            stop.cancel();
            server.bounded().await.unwrap().unwrap();
            ws_state.shutdown().bounded().await;
        }
    }

    #[tokio::test]
    async fn drain_between_last_check_and_admission_refuses_500_and_leaves_no_tasks() {
        use tokio_tungstenite::tungstenite::{Error as WsError, client::IntoClientRequest};

        let (state, keys, claims, _sessions) = refresh_state();
        let token = keys.issue(&claims).unwrap();
        let entered = Arc::new(tokio::sync::Notify::new());
        let release = Arc::new(tokio::sync::Notify::new());
        let hook_entered = Arc::clone(&entered);
        let hook_release = Arc::clone(&release);
        let hook: BeforeAdmitHook = Arc::new(move || {
            let hook_entered = Arc::clone(&hook_entered);
            let hook_release = Arc::clone(&hook_release);
            Box::pin(async move {
                hook_entered.notify_one();
                hook_release.notified().await;
            })
        });
        let registry = ConnectionRegistry::default();
        let ws_state = WsState::new(
            Arc::new(UnusedSender),
            Arc::new(UnusedSyncer),
            Arc::new(UnusedReceipts),
            Arc::new(InProcessWakeBus::default()),
            registry.clone(),
            CancellationToken::new(),
        )
        .with_before_admit_hook(hook);

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("ws://{}{}", listener.local_addr().unwrap(), paths::WS);
        let stop = CancellationToken::new();
        let server = tokio::spawn(crate::transport::http::serve(
            listener,
            router(state, ws_state.clone()),
            stop.clone(),
        ));

        let mut request = url.into_client_request().unwrap();
        request.headers_mut().insert(
            axum::http::header::AUTHORIZATION,
            format!("Bearer {token}").parse().unwrap(),
        );
        let connect = tokio::spawn(tokio_tungstenite::connect_async(request));

        tokio::time::timeout(std::time::Duration::from_secs(5), entered.notified())
            .await
            .expect("before_admit hook must be entered");
        assert_eq!(registry.pending_len(), 1);

        tokio::time::timeout(std::time::Duration::from_secs(2), ws_state.shutdown())
            .await
            .expect("shutdown must return immediately when no upgrade is admitted");
        release.notify_one();

        let res = tokio::time::timeout(std::time::Duration::from_secs(5), connect)
            .await
            .expect("upgrade must fail on drain")
            .unwrap();
        let response = match res {
            Err(WsError::Http(response)) => response,
            other => panic!("expected HTTP 500 refusal, got {other:?}"),
        };
        assert_eq!(response.status(), 500);
        let body: serde_json::Value =
            serde_json::from_slice(response.body().as_deref().unwrap()).unwrap();
        assert_eq!(body["code"], "internal");
        assert_eq!(registry.pending_len(), 0);
        assert!(registry.is_empty());
        assert!(ws_state.tasks.lock().unwrap().is_empty());

        stop.cancel();
        server.bounded().await.unwrap().unwrap();
    }

    #[tokio::test(start_paused = true)]
    async fn upgrade_wait_without_socket_clears_reservation_and_finishes_within_deadline_on_revocation_and_drain()
     {
        for by_drain in [false, true] {
            let (state, _keys, claims, _sessions) = refresh_state();
            let metrics = Arc::new(InMemoryCloseMetrics::default());
            let registry = ConnectionRegistry::default();
            let ws_state = WsState::new(
                Arc::new(UnusedSender),
                Arc::new(UnusedSyncer),
                Arc::new(UnusedReceipts),
                Arc::new(InProcessWakeBus::default()),
                registry.clone(),
                CancellationToken::new(),
            )
            .with_close_metrics(Arc::clone(&metrics) as Arc<dyn WsCloseMetrics>);

            let pending = registry.reserve(ConnectionIdentity {
                user_id: claims.user_id,
                device_id: claims.device_id,
                session_id: claims.session_id,
                family: Some(FAMILY),
            });
            let (_socket_tx, socket_rx) = oneshot::channel::<FakeSocket>();
            assert!(ws_state.admit_upgrade(
                claims.clone(),
                FAMILY,
                pending,
                Arc::clone(&state.auth),
                socket_rx,
            ));
            assert_eq!(registry.pending_len(), 1);
            assert_eq!(ws_state.tasks.lock().unwrap().len(), 1);

            if by_drain {
                let shutdown = ws_state.shutdown();
                tokio::pin!(shutdown);
                assert!(futures_util::poll!(&mut shutdown).is_pending());
                tokio::time::advance(
                    super::super::CLOSE_TIMEOUT - std::time::Duration::from_millis(1),
                )
                .await;
                assert!(futures_util::poll!(&mut shutdown).is_pending());
                assert_eq!(registry.pending_len(), 1);
                tokio::time::advance(std::time::Duration::from_millis(1)).await;
                shutdown.bounded().await;
                assert_eq!(
                    metrics.deadline_expiries(super::super::CloseReason::ServerDraining),
                    1
                );
            } else {
                registry.revoke_session(claims.session_id);
                tokio::time::advance(
                    super::super::CLOSE_TIMEOUT - std::time::Duration::from_millis(1),
                )
                .await;
                tokio::task::yield_now().await;
                assert_eq!(registry.pending_len(), 1);
                tokio::time::advance(std::time::Duration::from_millis(1)).await;
                tokio::task::yield_now().await;
                assert_eq!(registry.pending_len(), 0);
                ws_state.shutdown().bounded().await;
                assert_eq!(
                    metrics.deadline_expiries(super::super::CloseReason::SessionRevoked),
                    1
                );
            }
            assert_eq!(registry.pending_len(), 0);
            assert!(ws_state.tasks.lock().unwrap().is_empty());
        }
    }

    #[tokio::test(start_paused = true)]
    async fn failed_upgrade_dropped_sender_frees_reservation_at_once() {
        let (state, _keys, claims, _sessions) = refresh_state();
        let metrics = Arc::new(InMemoryCloseMetrics::default());
        let registry = ConnectionRegistry::default();
        let ws_state = WsState::new(
            Arc::new(UnusedSender),
            Arc::new(UnusedSyncer),
            Arc::new(UnusedReceipts),
            Arc::new(InProcessWakeBus::default()),
            registry.clone(),
            CancellationToken::new(),
        )
        .with_close_metrics(Arc::clone(&metrics) as Arc<dyn WsCloseMetrics>);

        let pending = registry.reserve(ConnectionIdentity {
            user_id: claims.user_id,
            device_id: claims.device_id,
            session_id: claims.session_id,
            family: Some(FAMILY),
        });
        let (socket_tx, socket_rx) = oneshot::channel::<FakeSocket>();
        assert!(ws_state.admit_upgrade(
            claims,
            FAMILY,
            pending,
            Arc::clone(&state.auth),
            socket_rx
        ));
        assert_eq!(registry.pending_len(), 1);
        drop(socket_tx);

        tokio::time::timeout(std::time::Duration::from_millis(50), async {
            let mut tasks = std::mem::take(&mut *ws_state.tasks.lock().unwrap());
            while let Some(res) = tasks.join_next().await {
                res.unwrap().unwrap();
            }
        })
        .await
        .expect("dropped sender must free reservation and finish task at once");
        assert_eq!(registry.pending_len(), 0);
        assert!(ws_state.tasks.lock().unwrap().is_empty());
        assert_eq!(
            metrics.deadline_expiries(super::super::CloseReason::SessionRevoked),
            0
        );
        assert_eq!(
            metrics.deadline_expiries(super::super::CloseReason::ServerDraining),
            0
        );
    }

    #[tokio::test]
    async fn real_loopback_blocked_socket_owner_drops_socket_and_finishes_within_bound() {
        use futures_util::StreamExt;
        use std::sync::atomic::Ordering;
        use tokio_tungstenite::tungstenite::{Message as TungMsg, client::IntoClientRequest};

        for by_drain in [false, true] {
            let (state, keys, claims, _sessions) = refresh_state();
            let token = keys.issue(&claims).unwrap();
            let metrics = Arc::new(InMemoryCloseMetrics::default());
            let registry = ConnectionRegistry::default();
            let write_probe = WriteBlockProbe::default();
            let ws_state = WsState::new(
                Arc::new(UnusedSender),
                Arc::new(UnusedSyncer),
                Arc::new(UnusedReceipts),
                Arc::new(InProcessWakeBus::default()),
                registry.clone(),
                CancellationToken::new(),
            )
            .with_close_metrics(Arc::clone(&metrics) as Arc<dyn WsCloseMetrics>)
            .with_write_probe(write_probe.clone());

            let srv_sock = tokio::net::TcpSocket::new_v4().unwrap();
            srv_sock.set_send_buffer_size(4096).unwrap();
            srv_sock.bind("127.0.0.1:0".parse().unwrap()).unwrap();
            let listener = srv_sock.listen(128).unwrap();
            let addr = listener.local_addr().unwrap();
            let url = format!("ws://{addr}{}", paths::WS);
            let stop = CancellationToken::new();
            let server = tokio::spawn(crate::transport::http::serve(
                listener,
                router(state, ws_state.clone()),
                stop.clone(),
            ));

            let cli_sock = tokio::net::TcpSocket::new_v4().unwrap();
            cli_sock.set_recv_buffer_size(4096).unwrap();
            let stream = cli_sock.connect(addr).bounded().await.unwrap();
            let mut request = url.into_client_request().unwrap();
            request.headers_mut().insert(
                axum::http::header::AUTHORIZATION,
                format!("Bearer {token}").parse().unwrap(),
            );
            let (mut client_ws, _) = tokio_tungstenite::client_async(request, stream)
                .bounded()
                .await
                .unwrap();

            await_registration(&registry).await;
            assert_actor_and_socket_owner_tracked(&ws_state.tasks);

            // Peer never reads; fill small TCP buffers and the socket-owner queue until a write really blocks.
            let payload = "x".repeat(60 * 1024);
            tokio::time::timeout(std::time::Duration::from_secs(10), async {
                let mut sent_frames = 0usize;
                loop {
                    assert!(
                        sent_frames < 240,
                        "socket write must block before filling outbound queue"
                    );
                    let accepted = write_probe.sink_accepted.notified();
                    let full = write_probe.sink_full.notified();
                    let closed = write_probe.sink_closed.notified();
                    tokio::pin!(accepted, full, closed);
                    registry.send_to_user(claims.user_id, WsFrame::Text(payload.clone()));
                    sent_frames += 1;
                    tokio::select! {
                        biased;
                        () = &mut full => break,
                        () = &mut closed => panic!("sink closed before write blocked"),
                        () = &mut accepted => {}
                    }
                }
                loop {
                    let blocked = write_probe.write_blocked.notified();
                    if write_probe.write_pending.load(Ordering::Acquire) {
                        break;
                    }
                    blocked.await;
                }
            })
            .await
            .expect("real socket did not block within 10s");
            assert_actor_and_socket_owner_tracked(&ws_state.tasks);
            // Queue one extra unsent frame to prove queued items are discarded too.
            registry.send_to_user(claims.user_id, WsFrame::Text("unsent".into()));

            if by_drain {
                tokio::time::timeout(std::time::Duration::from_secs(10), ws_state.shutdown())
                    .await
                    .expect("drain must await both tasks and finish within bound");
                assert_eq!(
                    metrics.deadline_expiries(super::super::CloseReason::ServerDraining),
                    1
                );
            } else {
                registry.revoke_session(claims.session_id);
                let tasks_finished =
                    tokio::time::timeout(std::time::Duration::from_secs(10), async {
                        loop {
                            let mut tasks = {
                                let mut guard = ws_state.tasks.lock().unwrap();
                                std::mem::take(&mut *guard)
                            };
                            if tasks.is_empty() {
                                break;
                            }
                            while let Some(res) = tasks.join_next().await {
                                res.unwrap().unwrap();
                            }
                        }
                    })
                    .await;
                assert!(
                    tasks_finished.is_ok(),
                    "revocation must finish actor and socket owner within bound"
                );
                assert_eq!(
                    metrics.deadline_expiries(super::super::CloseReason::SessionRevoked),
                    1
                );
            }

            assert!(ws_state.tasks.lock().unwrap().is_empty());
            assert!(registry.is_empty());
            assert_eq!(registry.closing_len(), 0);

            // Draining the peer must reach EOF/reset without receiving a close frame,
            // proving the server dropped the real socket at the deadline.
            let mut saw_close_frame = false;
            tokio::time::timeout(std::time::Duration::from_secs(5), async {
                while let Some(item) = client_ws.next().await {
                    match item {
                        Ok(TungMsg::Close(_)) => saw_close_frame = true,
                        Ok(_) => continue,
                        Err(_) => break,
                    }
                }
            })
            .await
            .expect("peer must observe dropped socket");
            assert!(!saw_close_frame);

            stop.cancel();
            server.bounded().await.unwrap().unwrap();
            ws_state.shutdown().bounded().await;
        }
    }

    #[path = "refresh_tests.rs"]
    mod refresh_tests;
}
