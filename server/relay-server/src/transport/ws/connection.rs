use super::{
    handler::{peek_request_id, rate_limited_frame},
    rate_limit::{FrameLimiter, FrameVerdict},
    registry::{ConnectionHandle, ConnectionIdentity, ConnectionRegistry, PendingConnection},
};
use relay_protocol::{CloseCode, limits::MAX_FRAME_BYTES};
use std::{future::Future, io, pin::Pin, sync::Arc, time::Duration};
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

/// Fixed points around replacement close-commit at which a [`ReplaceHook`] is awaited.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum ReplaceStage {
    /// Replacement was signalled; the close-commit lock decision has not run yet.
    BeforeCommit,
    /// Close-commit chose a close code under the registry lock; the close frame has not been sent yet.
    BeforeSend,
}

/// Test seam awaited at each [`ReplaceStage`], so tests can interleave revocation
/// deterministically with replacement close-commit. Production composition roots never set one.
pub type ReplaceHook =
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
}

/// Handles text frames serially and optionally queues a reply; routing belongs to the caller.
pub trait InboundHandler: Send + 'static {
    fn handle(&mut self, text: String) -> impl Future<Output = io::Result<Option<WsFrame>>> + Send;

    /// Absolute access-token expiry plus grace, when this handler requires authentication.
    fn auth_deadline(&self) -> Option<Instant> {
        None
    }

    /// Optional background wake hook; default pends forever.
    fn next_wake(&mut self) -> impl Future<Output = io::Result<()>> + Send {
        std::future::pending()
    }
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
        None,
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
    replace_hook: ReplaceHook,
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
    replace_hook: Option<ReplaceHook>,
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
        let _registration = registration;
        run(
            source,
            sink,
            handler,
            outbound,
            registry,
            task_handle,
            drain,
            replace_hook,
        )
        .await
    });
    handle
}

#[allow(clippy::too_many_arguments)]
async fn run<S: FrameSource, T: FrameSink, H: InboundHandler>(
    mut source: S,
    mut sink: T,
    mut handler: H,
    outbound: mpsc::Receiver<WsFrame>,
    registry: ConnectionRegistry,
    handle: ConnectionHandle,
    drain: CancellationToken,
    replace_hook: Option<ReplaceHook>,
) -> io::Result<()> {
    let (activity, last_activity) = watch::channel(Instant::now());
    let (expiry, deadline) = watch::channel(handler.auth_deadline());
    tokio::select! {
        biased;
        _ = drain.cancelled() => sink.close(CloseCode::ServerDraining).await,
        _ = handle.revoke.cancelled() => sink.close(CloseCode::SessionRevoked).await,
        _ = handle.replace.cancelled() => {
            if let Some(hook) = &replace_hook {
                hook(ReplaceStage::BeforeCommit).await;
            }
            let code = registry.commit_replace(&handle);
            if let Some(hook) = &replace_hook {
                hook(ReplaceStage::BeforeSend).await;
            }
            sink.close(code).await
        }
        _ = handle.overflow.cancelled() => sink.close(CloseCode::SlowConsumer).await,
        _ = auth_expired(deadline) => sink.close(CloseCode::Unauthorized).await,
        _ = idle(last_activity) => sink.send(WsFrame::Close(Some(1000))).await,
        result = write_frames(&mut sink, outbound) => result,
        result = read_frames(&mut source, &mut handler, &handle, activity, expiry) => {
            if handle.overflow.is_cancelled() {
                return sink.close(CloseCode::SlowConsumer).await;
            }
            if let Some(close) = result? {
                sink.send(close).await?;
            }
            Ok(())
        }
    }
}

async fn read_frames<S: FrameSource, H: InboundHandler>(
    source: &mut S,
    handler: &mut H,
    handle: &ConnectionHandle,
    activity: watch::Sender<Instant>,
    expiry: watch::Sender<Option<Instant>>,
) -> io::Result<Option<WsFrame>> {
    let mut limiter = FrameLimiter::new(Instant::now());
    loop {
        tokio::select! {
            frame = source.next() => {
                let Some(frame) = frame? else {
                    return Ok(None);
                };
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
                        WsFrame::Close(code) => return Ok(Some(WsFrame::Close(code))),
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
                    if matches!(reply, WsFrame::Close(_)) {
                        return Ok(Some(reply));
                    }
                    handle.try_send(reply).map_err(|_| {
                        io::Error::new(io::ErrorKind::BrokenPipe, "outbound queue unavailable")
                    })?;
                }
            }
            wake = handler.next_wake() => {
                wake?;
            }
        }
        if handle.overflow.is_cancelled() {
            return Ok(None);
        }
    }
}

async fn write_frames<T: FrameSink>(
    sink: &mut T,
    mut outbound: mpsc::Receiver<WsFrame>,
) -> io::Result<()> {
    let mut heartbeat = interval_at(Instant::now() + HEARTBEAT_INTERVAL, HEARTBEAT_INTERVAL);
    heartbeat.set_missed_tick_behavior(MissedTickBehavior::Skip);
    loop {
        let frame = tokio::select! {
            _ = heartbeat.tick() => WsFrame::Ping(Vec::new()),
            frame = outbound.recv() => match frame { Some(frame) => frame, None => return Ok(()) },
        };
        let is_close = matches!(frame, WsFrame::Close(_));
        sink.send(frame).await?;
        if is_close {
            return Ok(());
        }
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
