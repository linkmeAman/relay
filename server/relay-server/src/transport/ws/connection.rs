use super::{
    handler::{peek_request_id, rate_limited_frame},
    metrics::{CloseOutcome, CloseReason, InMemoryCloseMetrics, WsCloseMetrics},
    rate_limit::{FrameLimiter, FrameVerdict},
    registry::{ConnectionHandle, ConnectionIdentity, ConnectionRegistry, PendingConnection},
};
use relay_protocol::{CloseCode, limits::MAX_FRAME_BYTES};
#[cfg(test)]
use std::pin::Pin;
use std::{future::Future, io, sync::Arc, time::Duration};
use tokio::{
    sync::{mpsc, watch},
    task::JoinSet,
    time::{Instant, MissedTickBehavior, interval_at, sleep_until},
};
use tokio_util::sync::CancellationToken;

/// WebSocket ping cadence (PRO-026).
pub const HEARTBEAT_INTERVAL: Duration = Duration::from_secs(20);
/// Maximum time without an inbound frame (PRO-028).
pub const IDLE_TIMEOUT: Duration = Duration::from_secs(60);
/// Server-side upper bound to finish every WebSocket closure (`ADR-052`).
pub const CLOSE_TIMEOUT: Duration = Duration::from_secs(2);

/// Fixed points around replacement close-commit at which a [`ReplaceHook`] is awaited.
#[cfg(test)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ReplaceStage {
    /// Replacement was signalled; the close-commit lock decision has not run yet.
    BeforeCommit,
    /// Close-commit chose a close code under the registry lock; the close frame has not been sent yet.
    BeforeSend,
}

/// Test seam awaited at each [`ReplaceStage`], so tests can interleave revocation
/// deterministically with replacement close-commit. Compiled only for tests.
#[cfg(test)]
pub(super) type ReplaceHook =
    Arc<dyn Fn(ReplaceStage) -> Pin<Box<dyn Future<Output = ()> + Send>> + Send + Sync>;

/// Transport frames whose payloads are redacted in diagnostics (SEC-001).
#[derive(Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum WsFrame {
    Text(String),
    Ping(Vec<u8>),
    Pong(Vec<u8>),
    Close(Option<u16>),
}

impl std::fmt::Debug for WsFrame {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Text(_) => f.write_str("Text([REDACTED])"),
            Self::Ping(_) => f.write_str("Ping([REDACTED])"),
            Self::Pong(_) => f.write_str("Pong([REDACTED])"),
            Self::Close(code) => f.debug_tuple("Close").field(code).finish(),
        }
    }
}

/// Reads must be cancellation safe; EOF is `Ok(None)`, I/O failure is `Err`.
pub trait FrameSource: Send + 'static {
    fn next(&mut self) -> impl Future<Output = io::Result<Option<WsFrame>>> + Send;
}

/// Sends may be cancelled to close the connection. Normal closes use `send(Close(..))`.
pub trait FrameSink: Send + 'static {
    fn send(&mut self, frame: WsFrame) -> impl Future<Output = io::Result<()>> + Send;
    /// Closes are typed: only the PRO-019 private-range `CloseCode` values can be sent.
    fn close(&mut self, code: CloseCode) -> impl Future<Output = io::Result<()>> + Send;

    /// Sends one final frame (such as `unsupported_version` before `4003`, `PRO-016`)
    /// immediately before closing, sharing the connection's close deadline (`ADR-052`).
    fn close_with_preface(
        &mut self,
        preface: WsFrame,
        code: CloseCode,
    ) -> impl Future<Output = io::Result<()>> + Send {
        async move {
            self.send(preface).await?;
            self.close(code).await
        }
    }
}

/// Handles text frames serially and optionally queues a reply; routing belongs to the caller.
pub trait InboundHandler: Send + 'static {
    fn handle(&mut self, text: String) -> impl Future<Output = io::Result<Option<WsFrame>>> + Send;

    /// Absolute access-token expiry plus grace, when this handler requires authentication.
    fn auth_deadline(&self) -> Option<Instant> {
        None
    }

    /// Waits until a page is owed to this connection; default pends forever. It does no I/O and
    /// loses nothing when dropped: an owed page stays owed until [`Self::catch_up`].
    fn next_wake(&mut self) -> impl Future<Output = io::Result<()>> + Send {
        std::future::pending()
    }

    /// Reads and queues one owed page. Inbound frames wait for it instead of cancelling it; only
    /// closing the connection drops it. No default body: a wrapper that forwards `next_wake` but
    /// not this method would owe the same page forever.
    fn catch_up(&mut self) -> impl Future<Output = io::Result<()>> + Send;
}

/// Registers a connection and tracks its actor in the caller's task set.
/// The caller must observe task results and cancel `drain` before awaiting shutdown.
pub fn spawn<S: FrameSource, T: FrameSink, H: InboundHandler>(
    tasks: &mut JoinSet<io::Result<()>>,
    registry: ConnectionRegistry,
    identity: ConnectionIdentity,
    source: S,
    sink: T,
    handler: H,
    drain: CancellationToken,
) -> ConnectionHandle {
    spawn_with(tasks, registry, identity, source, sink, |_| handler, drain)
}

/// Registers a connection and passes its bounded [`ConnectionHandle`] to the handler factory.
pub fn spawn_with<S, T, H, F>(
    tasks: &mut JoinSet<io::Result<()>>,
    registry: ConnectionRegistry,
    identity: ConnectionIdentity,
    source: S,
    sink: T,
    make_handler: F,
    drain: CancellationToken,
) -> ConnectionHandle
where
    S: FrameSource,
    T: FrameSink,
    H: InboundHandler,
    F: FnOnce(ConnectionHandle) -> H,
{
    spawn_reserved(
        tasks,
        registry.reserve(identity),
        source,
        sink,
        make_handler,
        drain,
        Arc::new(InMemoryCloseMetrics::default()),
    )
}

#[cfg(test)]
#[allow(clippy::too_many_arguments)]
pub(super) fn spawn_with_metrics<S, T, H, F>(
    tasks: &mut JoinSet<io::Result<()>>,
    registry: ConnectionRegistry,
    identity: ConnectionIdentity,
    source: S,
    sink: T,
    make_handler: F,
    drain: CancellationToken,
    metrics: Arc<dyn WsCloseMetrics>,
) -> ConnectionHandle
where
    S: FrameSource,
    T: FrameSink,
    H: InboundHandler,
    F: FnOnce(ConnectionHandle) -> H,
{
    spawn_reserved(
        tasks,
        registry.reserve(identity),
        source,
        sink,
        make_handler,
        drain,
        metrics,
    )
}

#[cfg(test)]
#[allow(clippy::too_many_arguments)]
pub(super) fn spawn_with_replace_hook<S, T, H, F>(
    tasks: &mut JoinSet<io::Result<()>>,
    registry: ConnectionRegistry,
    identity: ConnectionIdentity,
    source: S,
    sink: T,
    make_handler: F,
    drain: CancellationToken,
    metrics: Arc<dyn WsCloseMetrics>,
    replace_hook: ReplaceHook,
) -> ConnectionHandle
where
    S: FrameSource,
    T: FrameSink,
    H: InboundHandler,
    F: FnOnce(ConnectionHandle) -> H,
{
    spawn_reserved_with_hook(
        tasks,
        registry.reserve(identity),
        source,
        sink,
        make_handler,
        drain,
        metrics,
        Some(replace_hook),
    )
}

/// Admits a connection reserved by [`ConnectionRegistry::reserve`] and spawns its actor.
///
/// A reservation that a revocation reached stays out of the registry and closes with
/// 4002 before it handles any frame (SEC-011, PRO-033).
#[allow(clippy::too_many_arguments)]
pub(super) fn spawn_reserved<S, T, H, F>(
    tasks: &mut JoinSet<io::Result<()>>,
    pending: PendingConnection,
    source: S,
    sink: T,
    make_handler: F,
    drain: CancellationToken,
    metrics: Arc<dyn WsCloseMetrics>,
) -> ConnectionHandle
where
    S: FrameSource,
    T: FrameSink,
    H: InboundHandler,
    F: FnOnce(ConnectionHandle) -> H,
{
    spawn_reserved_inner(
        tasks,
        pending,
        source,
        sink,
        make_handler,
        drain,
        metrics,
        #[cfg(test)]
        None,
    )
}

#[cfg(test)]
#[allow(clippy::too_many_arguments)]
pub(super) fn spawn_reserved_with_hook<S, T, H, F>(
    tasks: &mut JoinSet<io::Result<()>>,
    pending: PendingConnection,
    source: S,
    sink: T,
    make_handler: F,
    drain: CancellationToken,
    metrics: Arc<dyn WsCloseMetrics>,
    replace_hook: Option<ReplaceHook>,
) -> ConnectionHandle
where
    S: FrameSource,
    T: FrameSink,
    H: InboundHandler,
    F: FnOnce(ConnectionHandle) -> H,
{
    spawn_reserved_inner(
        tasks,
        pending,
        source,
        sink,
        make_handler,
        drain,
        metrics,
        replace_hook,
    )
}

#[allow(clippy::too_many_arguments)]
fn spawn_reserved_inner<S, T, H, F>(
    tasks: &mut JoinSet<io::Result<()>>,
    pending: PendingConnection,
    source: S,
    sink: T,
    make_handler: F,
    drain: CancellationToken,
    metrics: Arc<dyn WsCloseMetrics>,
    #[cfg(test)] replace_hook: Option<ReplaceHook>,
) -> ConnectionHandle
where
    S: FrameSource,
    T: FrameSink,
    H: InboundHandler,
    F: FnOnce(ConnectionHandle) -> H,
{
    let registry = pending.registry();
    let handle = pending.handle().clone();
    let handler = make_handler(handle.clone());
    // Capture the guard before spawning so abort-before-first-poll also unregisters.
    let (registration, outbound) = pending.admit();
    let task_handle = handle.clone();
    tasks.spawn(async move {
        run(
            registration,
            source,
            sink,
            handler,
            outbound,
            registry,
            task_handle,
            drain,
            metrics,
            #[cfg(test)]
            replace_hook,
        )
        .await
    });
    handle
}

enum CloseAction {
    Code(CloseReason, CloseCode),
    Frame(CloseReason, WsFrame),
    WithPreface(CloseReason, WsFrame, CloseCode),
    Replace,
}

enum ReadExit {
    Eof,
    PeerClose(Option<u16>),
    HandlerClose(Option<u16>),
}

fn take_protocol_close(handle: &ConnectionHandle) -> CloseAction {
    let pending = handle
        .protocol_close
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .take();
    match pending {
        Some((preface, code)) => {
            CloseAction::WithPreface(CloseReason::ProtocolViolation, preface, code)
        }
        None => CloseAction::Code(CloseReason::ProtocolViolation, CloseCode::ProtocolViolation),
    }
}

fn take_peer_close(handle: &ConnectionHandle) -> Option<u16> {
    handle
        .peer_close
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .take()
        .flatten()
}

#[allow(clippy::too_many_arguments)]
async fn run<S: FrameSource, T: FrameSink, H: InboundHandler>(
    registration: super::registry::Registration,
    mut source: S,
    mut sink: T,
    mut handler: H,
    outbound: mpsc::Receiver<WsFrame>,
    registry: ConnectionRegistry,
    handle: ConnectionHandle,
    drain: CancellationToken,
    metrics: Arc<dyn WsCloseMetrics>,
    #[cfg(test)] replace_hook: Option<ReplaceHook>,
) -> io::Result<()> {
    let (activity, last_activity) = watch::channel(Instant::now());
    let (expiry, deadline) = watch::channel(handler.auth_deadline());

    let action = tokio::select! {
        biased;
        _ = drain.cancelled() => {
            handle.trigger_close_deadline();
            Some(CloseAction::Code(CloseReason::ServerDraining, CloseCode::ServerDraining))
        }
        _ = handle.revoke.cancelled() => {
            handle.trigger_close_deadline();
            Some(CloseAction::Code(CloseReason::SessionRevoked, CloseCode::SessionRevoked))
        }
        _ = handle.replace.cancelled() => {
            handle.trigger_close_deadline();
            Some(CloseAction::Replace)
        }
        _ = handle.overflow.cancelled() => {
            handle.trigger_close_deadline();
            Some(CloseAction::Code(CloseReason::SlowConsumer, CloseCode::SlowConsumer))
        }
        _ = handle.protocol_close_token.cancelled() => {
            handle.trigger_close_deadline();
            Some(take_protocol_close(&handle))
        }
        _ = handle.peer_close_token.cancelled() => {
            handle.trigger_close_deadline();
            Some(CloseAction::Frame(
                CloseReason::PeerClosed,
                WsFrame::Close(take_peer_close(&handle)),
            ))
        }
        _ = auth_expired(deadline) => {
            handle.trigger_close_deadline();
            Some(CloseAction::Code(CloseReason::Unauthorized, CloseCode::Unauthorized))
        }
        _ = idle(last_activity) => {
            handle.trigger_close_deadline();
            Some(CloseAction::Frame(CloseReason::IdleTimeout, WsFrame::Close(Some(1000))))
        }
        result = write_frames(&mut sink, outbound) => {
            match result? {
                Some(WsFrame::Close(code)) => {
                    handle.trigger_close_deadline();
                    Some(CloseAction::Frame(
                        CloseReason::from_code(code),
                        WsFrame::Close(code),
                    ))
                }
                _ => None,
            }
        }
        result = read_frames(&mut source, &mut handler, &handle, activity, expiry) => {
            if handle.overflow.is_cancelled() {
                handle.trigger_close_deadline();
                Some(CloseAction::Code(CloseReason::SlowConsumer, CloseCode::SlowConsumer))
            } else if handle.protocol_close_token.is_cancelled() {
                handle.trigger_close_deadline();
                Some(take_protocol_close(&handle))
            } else if handle.peer_close_token.is_cancelled() {
                handle.trigger_close_deadline();
                Some(CloseAction::Frame(
                    CloseReason::PeerClosed,
                    WsFrame::Close(take_peer_close(&handle)),
                ))
            } else {
                match result? {
                    ReadExit::Eof => None,
                    ReadExit::PeerClose(code) => {
                        handle.trigger_close_deadline();
                        Some(CloseAction::Frame(CloseReason::PeerClosed, WsFrame::Close(code)))
                    }
                    ReadExit::HandlerClose(code) => {
                        handle.trigger_close_deadline();
                        Some(CloseAction::Frame(
                            CloseReason::from_code(code),
                            WsFrame::Close(code),
                        ))
                    }
                }
            }
        }
    };

    let Some(action) = action else {
        drop(sink);
        drop(registration);
        return Ok(());
    };

    let (started_at, close_deadline) = handle.trigger_close_deadline();

    let (reason, outcome, result) = match action {
        CloseAction::Replace => {
            let mut decided_reason = None;
            let close_fut = async {
                #[cfg(test)]
                if let Some(hook) = &replace_hook {
                    hook(ReplaceStage::BeforeCommit).await;
                }
                let code = registry.commit_replace(&handle);
                let reason = CloseReason::from_code(Some(code.as_u16()));
                decided_reason = Some(reason);
                #[cfg(test)]
                if let Some(hook) = &replace_hook {
                    hook(ReplaceStage::BeforeSend).await;
                }
                sink.close(code).await
            };
            tokio::select! {
                biased;
                _ = sleep_until(close_deadline) => {
                    let reason = decided_reason.unwrap_or_else(|| {
                        if handle.revoke.is_cancelled() {
                            CloseReason::SessionRevoked
                        } else {
                            CloseReason::ConnectionReplaced
                        }
                    });
                    (reason, CloseOutcome::DeadlineExpired, Ok(()))
                }
                res = close_fut => {
                    let reason = decided_reason.unwrap_or(CloseReason::ConnectionReplaced);
                    match res {
                        Ok(()) => (reason, CloseOutcome::Completed, Ok(())),
                        Err(err) => (reason, CloseOutcome::Error, Err(err)),
                    }
                }
            }
        }
        CloseAction::Code(reason, code) => {
            tokio::select! {
                biased;
                _ = sleep_until(close_deadline) => (reason, CloseOutcome::DeadlineExpired, Ok(())),
                res = sink.close(code) => match res {
                    Ok(()) => (reason, CloseOutcome::Completed, Ok(())),
                    Err(err) => (reason, CloseOutcome::Error, Err(err)),
                }
            }
        }
        CloseAction::Frame(reason, frame) => {
            tokio::select! {
                biased;
                _ = sleep_until(close_deadline) => (reason, CloseOutcome::DeadlineExpired, Ok(())),
                res = sink.send(frame) => match res {
                    Ok(()) => (reason, CloseOutcome::Completed, Ok(())),
                    Err(err) => (reason, CloseOutcome::Error, Err(err)),
                }
            }
        }
        CloseAction::WithPreface(reason, preface, code) => {
            tokio::select! {
                biased;
                _ = sleep_until(close_deadline) => (reason, CloseOutcome::DeadlineExpired, Ok(())),
                res = sink.close_with_preface(preface, code) => match res {
                    Ok(()) => (reason, CloseOutcome::Completed, Ok(())),
                    Err(err) => (reason, CloseOutcome::Error, Err(err)),
                }
            }
        }
    };

    drop(sink);
    drop(registration);
    metrics.record_close(
        reason,
        outcome,
        Instant::now().saturating_duration_since(started_at),
    );
    result
}

/// One unit of work for [`read_frames`].
enum Turn {
    Frame(Option<WsFrame>),
    Page,
}

/// Waits for a frame or an owed page. The first branch is the non-blocking look at the input that
/// did not have the last turn, so the two strictly alternate while both are ready. `select!` does
/// not poll with a spent task budget, so a ready frame cannot look absent. Both waits are
/// cancellation safe.
async fn next_turn<S: FrameSource, H: InboundHandler>(
    source: &mut S,
    handler: &mut H,
    frame_first: bool,
) -> io::Result<Turn> {
    if frame_first {
        tokio::select! {
            biased;
            frame = source.next() => frame.map(Turn::Frame),
            wake = handler.next_wake() => wake.map(|()| Turn::Page),
        }
    } else {
        tokio::select! {
            biased;
            wake = handler.next_wake() => wake.map(|()| Turn::Page),
            frame = source.next() => frame.map(Turn::Frame),
        }
    }
}

async fn read_frames<S: FrameSource, H: InboundHandler>(
    source: &mut S,
    handler: &mut H,
    handle: &ConnectionHandle,
    activity: watch::Sender<Instant>,
    expiry: watch::Sender<Option<Instant>>,
) -> io::Result<ReadExit> {
    let mut limiter = FrameLimiter::new(Instant::now());
    let mut frame_first = true;
    loop {
        let turn = next_turn(source, handler, frame_first).await?;
        frame_first = matches!(turn, Turn::Page);
        match turn {
            Turn::Frame(None) => return Ok(ReadExit::Eof),
            Turn::Frame(Some(frame)) => {
                let now = Instant::now();
                activity.send_replace(now);
                // SEC-022 / PRO-025: one token per reassembled WebSocket message. Text,
                // binary, ping and pong count (the socket adapter forwards pings as pongs
                // after the library has answered them); a close always passes.
                let verdict = match frame {
                    WsFrame::Close(_) => FrameVerdict::Admit,
                    _ => limiter.check(now),
                };
                let reply = match (verdict, frame) {
                    (FrameVerdict::Drop, _) => None,
                    (FrameVerdict::Reject(wait), frame) => {
                        let request_id = match &frame {
                            WsFrame::Text(text) if text.len() <= MAX_FRAME_BYTES => {
                                peek_request_id(text)
                            }
                            _ => None,
                        };
                        Some(rate_limited_frame(request_id, wait)?)
                    }
                    (FrameVerdict::Admit, frame) => match frame {
                        WsFrame::Text(text) => handler.handle(text).await?,
                        WsFrame::Ping(data) => Some(WsFrame::Pong(data)),
                        WsFrame::Pong(_) => None,
                        WsFrame::Close(code) => return Ok(ReadExit::PeerClose(code)),
                    },
                };
                expiry.send_if_modified(|deadline| {
                    let updated = handler.auth_deadline();
                    if *deadline == updated {
                        return false;
                    }
                    *deadline = updated;
                    true
                });
                if let Some(reply) = reply {
                    if let WsFrame::Close(code) = reply {
                        return Ok(ReadExit::HandlerClose(code));
                    }
                    handle.try_send(reply).map_err(|_| {
                        io::Error::new(io::ErrorKind::BrokenPipe, "outbound queue unavailable")
                    })?;
                }
            }
            // Awaited here and not in the select, so a frame cannot cancel the page read.
            Turn::Page => handler.catch_up().await?,
        }
        if handle.overflow.is_cancelled() || handle.protocol_close_token.is_cancelled() {
            return Ok(ReadExit::Eof);
        }
    }
}

async fn write_frames<T: FrameSink>(
    sink: &mut T,
    mut outbound: mpsc::Receiver<WsFrame>,
) -> io::Result<Option<WsFrame>> {
    let mut heartbeat = interval_at(Instant::now() + HEARTBEAT_INTERVAL, HEARTBEAT_INTERVAL);
    heartbeat.set_missed_tick_behavior(MissedTickBehavior::Skip);
    loop {
        let frame = tokio::select! {
            _ = heartbeat.tick() => WsFrame::Ping(Vec::new()),
            frame = outbound.recv() => match frame {
                Some(frame) => frame,
                None => return Ok(None),
            },
        };
        if matches!(frame, WsFrame::Close(_)) {
            return Ok(Some(frame));
        }
        sink.send(frame).await?;
    }
}

async fn idle(mut last_activity: watch::Receiver<Instant>) {
    loop {
        let deadline = *last_activity.borrow_and_update() + IDLE_TIMEOUT;
        tokio::select! {
            biased;
            changed = last_activity.changed() => if changed.is_err() { return; },
            _ = sleep_until(deadline) => return,
        }
    }
}

async fn auth_expired(mut deadline: watch::Receiver<Option<Instant>>) {
    loop {
        let expires_at = *deadline.borrow_and_update();
        tokio::select! {
            biased;
            changed = deadline.changed() => if changed.is_err() { return; },
            _ = async {
                match expires_at {
                    Some(at) => sleep_until(at).await,
                    None => std::future::pending().await,
                }
            } => return,
        }
    }
}
