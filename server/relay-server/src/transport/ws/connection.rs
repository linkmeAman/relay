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

    /// Delay before the first periodic safety poll.
    fn poll_phase(&self) -> Duration {
        Duration::from_secs(15)
    }
    /// Whether a poll has another page to read.
    fn poll_pending(&self) -> bool {
        false
    }
    /// Starts a comparison or continues its next page.
    fn safety_poll(&mut self, _start: bool) -> impl Future<Output = io::Result<()>> + Send {
        async { Ok(()) }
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

fn take_close_with_preface(handle: &ConnectionHandle) -> CloseAction {
    let pending = handle
        .preface_close
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .take();
    match pending {
        Some((preface, code)) => {
            CloseAction::WithPreface(CloseReason::from_code(Some(code.as_u16())), preface, code)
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
        _ = handle.preface_close_token.cancelled() => {
            handle.trigger_close_deadline();
            Some(take_close_with_preface(&handle))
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
            } else if handle.preface_close_token.is_cancelled() {
                handle.trigger_close_deadline();
                Some(take_close_with_preface(&handle))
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
    Poll(bool),
    Tick,
}

/// Waits for a frame or an owed page. The first branch is the non-blocking look at the input that
/// did not have the last turn, so the two strictly alternate while both are ready. `select!` does
/// not poll with a spent task budget, so a ready frame cannot look absent. Both waits are
/// cancellation safe.
async fn next_turn<S: FrameSource, H: InboundHandler>(
    source: &mut S,
    handler: &mut H,
    frame_first: bool,
    deadline: Instant,
) -> io::Result<Turn> {
    let poll_pending = handler.poll_pending();
    if frame_first {
        tokio::select! {
            biased;
            _ = sleep_until(deadline) => Ok(Turn::Tick),
            frame = source.next() => frame.map(Turn::Frame),
            _ = async {}, if poll_pending => Ok(Turn::Poll(false)),
            wake = handler.next_wake() => wake.map(|()| Turn::Page),
        }
    } else {
        tokio::select! {
            biased;
            _ = sleep_until(deadline) => Ok(Turn::Tick),
            _ = async {}, if poll_pending => Ok(Turn::Poll(false)),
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
    let mut deadline = Instant::now() + handler.poll_phase();
    let mut owed = false;
    let mut owed_frame_allowed = false;
    loop {
        if Instant::now() >= deadline {
            if !owed {
                owed_frame_allowed = true;
            }
            owed = true;
            while deadline <= Instant::now() {
                deadline += Duration::from_secs(15);
            }
        }
        let turn = if owed && !handler.poll_pending() {
            let selected = tokio::select! {
                biased;
                frame = source.next(), if owed_frame_allowed => frame.map(Turn::Frame)?,
                _ = async {} => Turn::Poll(true),
            };
            owed_frame_allowed = false;
            owed = matches!(selected, Turn::Frame(_));
            selected
        } else {
            next_turn(source, handler, frame_first, deadline).await?
        };
        if owed && matches!(turn, Turn::Frame(_)) {
            owed_frame_allowed = false;
        }
        frame_first = matches!(turn, Turn::Page | Turn::Poll(_));
        match turn {
            Turn::Tick => {
                if !owed {
                    owed_frame_allowed = true;
                }
                owed = true;
                while deadline <= Instant::now() {
                    deadline += Duration::from_secs(15);
                }
            }
            Turn::Poll(start) => handler.safety_poll(start).await?,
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
                    (FrameVerdict::Reject(wait) | FrameVerdict::Close(wait), frame) => {
                        let request_id = match &frame {
                            WsFrame::Text(text) if text.len() <= MAX_FRAME_BYTES => {
                                peek_request_id(text)
                            }
                            _ => None,
                        };
                        let reply = rate_limited_frame(request_id, wait)?;
                        if matches!(verdict, FrameVerdict::Close(_)) {
                            handle.trigger_close_with_preface(reply, CloseCode::RateLimited);
                            return Ok(ReadExit::Eof);
                        }
                        Some(reply)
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
        if handle.overflow.is_cancelled() || handle.preface_close_token.is_cancelled() {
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

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod safety_poll_tests {
    use super::*;

    struct Source(mpsc::Receiver<WsFrame>);

    impl FrameSource for Source {
        async fn next(&mut self) -> io::Result<Option<WsFrame>> {
            Ok(self.0.recv().await)
        }
    }

    struct Handler(mpsc::Sender<&'static str>);

    impl InboundHandler for Handler {
        async fn handle(&mut self, _: String) -> io::Result<Option<WsFrame>> {
            self.0.send("frame").await.unwrap();
            Ok(None)
        }

        fn poll_phase(&self) -> Duration {
            Duration::from_secs(5)
        }

        async fn safety_poll(&mut self, start: bool) -> io::Result<()> {
            assert!(start);
            self.0.send("poll").await.unwrap();
            Ok(())
        }

        async fn catch_up(&mut self) -> io::Result<()> {
            unreachable!()
        }
    }

    struct HeldHandler {
        signals: mpsc::Sender<&'static str>,
        gate: Arc<tokio::sync::Semaphore>,
    }

    impl InboundHandler for HeldHandler {
        async fn handle(&mut self, text: String) -> io::Result<Option<WsFrame>> {
            if text == "hello" {
                self.signals.send("entered").await.unwrap();
                self.gate.acquire().await.unwrap().forget();
            } else {
                self.signals.send("frame").await.unwrap();
            }
            Ok(None)
        }

        fn poll_phase(&self) -> Duration {
            Duration::from_secs(5)
        }

        async fn safety_poll(&mut self, start: bool) -> io::Result<()> {
            assert!(start);
            self.signals.send("poll").await.unwrap();
            Ok(())
        }

        async fn catch_up(&mut self) -> io::Result<()> {
            unreachable!()
        }
    }

    #[tokio::test(start_paused = true)]
    async fn safety_poll_close_after_held_hello_and_owed_tick() {
        let (input, input_rx) = mpsc::channel(8);
        let (signals, mut signal_rx) = mpsc::channel(8);
        let gate = Arc::new(tokio::sync::Semaphore::new(0));
        let (handle, _outbound) = ConnectionHandle::channel(0);
        let (activity, _activity_rx) = watch::channel(Instant::now());
        let (expiry, _expiry_rx) = watch::channel(None);
        let worker_gate = Arc::clone(&gate);
        let task = tokio::spawn(async move {
            let mut source = Source(input_rx);
            let mut handler = HeldHandler {
                signals,
                gate: worker_gate,
            };
            read_frames(&mut source, &mut handler, &handle, activity, expiry).await
        });
        input.send(WsFrame::Text("hello".into())).await.unwrap();
        assert_eq!(signal_rx.recv().await, Some("entered"));
        tokio::time::advance(Duration::from_secs(46)).await;
        input.send(WsFrame::Text("waiting".into())).await.unwrap();
        assert!(signal_rx.try_recv().is_err());
        gate.add_permits(1);
        tokio::task::yield_now().await;
        assert_eq!(signal_rx.try_recv().unwrap(), "frame");
        assert_eq!(signal_rx.try_recv().unwrap(), "poll");
        assert!(signal_rx.try_recv().is_err());
        tokio::time::advance(Duration::from_secs(4)).await;
        tokio::task::yield_now().await;
        assert_eq!(signal_rx.try_recv().unwrap(), "poll");
        assert!(signal_rx.try_recv().is_err());
        input.send(WsFrame::Close(None)).await.unwrap();
        assert!(matches!(
            task.await.unwrap().unwrap(),
            ReadExit::PeerClose(None)
        ));
    }

    struct FairnessHandler {
        held: Arc<tokio::sync::Semaphore>,
        pages: Arc<tokio::sync::Semaphore>,
        signals: mpsc::Sender<&'static str>,
        page_count: usize,
        pending: bool,
    }

    impl InboundHandler for FairnessHandler {
        async fn handle(&mut self, text: String) -> io::Result<Option<WsFrame>> {
            if text == "held" {
                self.signals.send("held").await.unwrap();
                self.held.acquire().await.unwrap().forget();
            } else {
                self.signals.send("frame").await.unwrap();
            }
            Ok(None)
        }

        fn poll_phase(&self) -> Duration {
            Duration::from_secs(5)
        }
        fn poll_pending(&self) -> bool {
            self.pending
        }

        async fn safety_poll(&mut self, start: bool) -> io::Result<()> {
            assert_eq!(start, self.page_count == 0);
            self.page_count += 1;
            self.pending = true;
            self.signals.send("page").await.unwrap();
            self.pages.acquire().await.unwrap().forget();
            if self.page_count == 3 {
                self.pending = false;
            }
            Ok(())
        }

        async fn catch_up(&mut self) -> io::Result<()> {
            unreachable!()
        }
    }

    #[tokio::test(start_paused = true)]
    async fn safety_poll_fairness_ready_input_alternates_with_poll_pages() {
        let (input, input_rx) = mpsc::channel(32);
        let (signals, mut received) = mpsc::channel(32);
        let held = Arc::new(tokio::sync::Semaphore::new(0));
        let pages = Arc::new(tokio::sync::Semaphore::new(0));
        let (handle, _outbound) = ConnectionHandle::channel(0);
        let (activity, _activity_rx) = watch::channel(Instant::now());
        let (expiry, _expiry_rx) = watch::channel(None);
        let worker_held = Arc::clone(&held);
        let worker_pages = Arc::clone(&pages);
        let task = tokio::spawn(async move {
            let mut source = Source(input_rx);
            let mut handler = FairnessHandler {
                held: worker_held,
                pages: worker_pages,
                signals,
                page_count: 0,
                pending: false,
            };
            read_frames(&mut source, &mut handler, &handle, activity, expiry).await
        });
        input.send(WsFrame::Text("held".into())).await.unwrap();
        assert_eq!(received.recv().await, Some("held"));
        tokio::time::advance(Duration::from_secs(6)).await;
        for _ in 0..10 {
            input.send(WsFrame::Text("ready".into())).await.unwrap();
        }
        assert!(received.try_recv().is_err());
        held.add_permits(1);
        assert_eq!(received.recv().await, Some("frame"));
        assert_eq!(received.recv().await, Some("page"));
        assert!(received.try_recv().is_err());
        pages.add_permits(1);
        assert_eq!(received.recv().await, Some("frame"));
        assert_eq!(received.recv().await, Some("page"));
        assert!(received.try_recv().is_err());
        pages.add_permits(1);
        assert_eq!(received.recv().await, Some("frame"));
        assert_eq!(received.recv().await, Some("page"));
        assert!(received.try_recv().is_err());
        pages.add_permits(1);
        for _ in 0..7 {
            assert_eq!(received.recv().await, Some("frame"));
        }
        assert!(received.try_recv().is_err());
        input.send(WsFrame::Close(None)).await.unwrap();
        assert!(matches!(
            task.await.unwrap().unwrap(),
            ReadExit::PeerClose(None)
        ));
    }

    struct CancelPollHandler {
        gate: Arc<tokio::sync::Semaphore>,
        signals: mpsc::Sender<&'static str>,
        pending: bool,
        polls: usize,
    }

    impl InboundHandler for CancelPollHandler {
        async fn handle(&mut self, text: String) -> io::Result<Option<WsFrame>> {
            if text == "reset" {
                self.pending = false;
            }
            self.signals.send("frame").await.unwrap();
            Ok(None)
        }
        fn poll_phase(&self) -> Duration {
            Duration::from_secs(5)
        }
        fn poll_pending(&self) -> bool {
            self.pending
        }
        async fn safety_poll(&mut self, start: bool) -> io::Result<()> {
            assert!(start);
            self.polls += 1;
            self.signals.send("poll").await.unwrap();
            if self.polls == 1 {
                self.pending = true;
                self.gate.acquire().await.unwrap().forget();
            }
            Ok(())
        }
        async fn catch_up(&mut self) -> io::Result<()> {
            unreachable!()
        }
    }

    #[tokio::test(start_paused = true)]
    async fn owed_poll_after_frame_cancels_active_poll_does_not_take_second_frame() {
        let (input, input_rx) = mpsc::channel(8);
        let (signals, mut received) = mpsc::channel(8);
        let gate = Arc::new(tokio::sync::Semaphore::new(0));
        let worker_gate = Arc::clone(&gate);
        let (handle, _outbound) = ConnectionHandle::channel(0);
        let (activity, _activity_rx) = watch::channel(Instant::now());
        let (expiry, _expiry_rx) = watch::channel(None);
        let task = tokio::spawn(async move {
            let mut source = Source(input_rx);
            let mut handler = CancelPollHandler {
                gate: worker_gate,
                signals,
                pending: false,
                polls: 0,
            };
            read_frames(&mut source, &mut handler, &handle, activity, expiry).await
        });
        tokio::time::advance(Duration::from_secs(6)).await;
        assert_eq!(received.recv().await, Some("poll"));
        tokio::time::advance(Duration::from_secs(15)).await;
        input.send(WsFrame::Text("reset".into())).await.unwrap();
        input.send(WsFrame::Text("second".into())).await.unwrap();
        gate.add_permits(1);
        assert_eq!(received.recv().await, Some("frame"));
        assert_eq!(received.recv().await, Some("poll"));
        assert_eq!(received.recv().await, Some("frame"));
        input.send(WsFrame::Close(None)).await.unwrap();
        assert!(matches!(
            task.await.unwrap().unwrap(),
            ReadExit::PeerClose(None)
        ));
    }

    struct StateHandler {
        gate: Arc<tokio::sync::Semaphore>,
        signals: mpsc::Sender<(&'static str, Option<u64>)>,
        position: Option<u64>,
    }

    impl InboundHandler for StateHandler {
        async fn handle(&mut self, text: String) -> io::Result<Option<WsFrame>> {
            if text == "held" {
                self.signals.send(("held", self.position)).await.unwrap();
                self.gate.acquire().await.unwrap().forget();
            } else {
                match text.as_str() {
                    "reset" | "failed_hello" => self.position = None,
                    "successful_hello" => self.position = Some(7),
                    "ack" => {}
                    "second" => self.position = Some(99),
                    _ => unreachable!(),
                }
                self.signals.send(("frame", self.position)).await.unwrap();
            }
            Ok(None)
        }

        fn poll_phase(&self) -> Duration {
            Duration::from_secs(5)
        }

        async fn safety_poll(&mut self, start: bool) -> io::Result<()> {
            assert!(start);
            self.signals.send(("poll", self.position)).await.unwrap();
            Ok(())
        }

        async fn catch_up(&mut self) -> io::Result<()> {
            unreachable!()
        }
    }

    #[tokio::test(start_paused = true)]
    async fn safety_poll_waiting_frame_uses_the_changed_position() {
        for (frame, expected) in [
            ("reset", None),
            ("successful_hello", Some(7)),
            ("failed_hello", None),
            ("ack", Some(1)),
        ] {
            let (input, input_rx) = mpsc::channel(8);
            let (signals, mut received) = mpsc::channel(8);
            let gate = Arc::new(tokio::sync::Semaphore::new(0));
            let worker_gate = Arc::clone(&gate);
            let (handle, _outbound) = ConnectionHandle::channel(0);
            let (activity, _activity_rx) = watch::channel(Instant::now());
            let (expiry, _expiry_rx) = watch::channel(None);
            let task = tokio::spawn(async move {
                let mut source = Source(input_rx);
                let mut handler = StateHandler {
                    gate: worker_gate,
                    signals,
                    position: Some(1),
                };
                read_frames(&mut source, &mut handler, &handle, activity, expiry).await
            });
            input.send(WsFrame::Text("held".into())).await.unwrap();
            assert_eq!(received.recv().await, Some(("held", Some(1))));
            tokio::time::advance(Duration::from_secs(6)).await;
            input.send(WsFrame::Text(frame.into())).await.unwrap();
            input.send(WsFrame::Text("second".into())).await.unwrap();
            assert!(received.try_recv().is_err());
            gate.add_permits(1);
            tokio::task::yield_now().await;
            assert_eq!(received.try_recv().unwrap(), ("frame", expected));
            assert_eq!(received.try_recv().unwrap(), ("poll", expected));
            assert_eq!(received.try_recv().unwrap(), ("frame", Some(99)));
            assert!(received.try_recv().is_err());
            input.send(WsFrame::Close(None)).await.unwrap();
            assert!(matches!(
                task.await.unwrap().unwrap(),
                ReadExit::PeerClose(None)
            ));
        }
    }

    struct HeldPageHandler {
        wake: mpsc::Receiver<()>,
        signals: mpsc::Sender<&'static str>,
        gate: Arc<tokio::sync::Semaphore>,
    }

    impl InboundHandler for HeldPageHandler {
        async fn handle(&mut self, _: String) -> io::Result<Option<WsFrame>> {
            Ok(None)
        }

        fn poll_phase(&self) -> Duration {
            Duration::from_secs(5)
        }

        async fn next_wake(&mut self) -> io::Result<()> {
            if self.wake.recv().await.is_none() {
                return std::future::pending().await;
            }
            Ok(())
        }

        async fn catch_up(&mut self) -> io::Result<()> {
            self.signals.send("page").await.unwrap();
            self.gate.acquire().await.unwrap().forget();
            Ok(())
        }

        async fn safety_poll(&mut self, start: bool) -> io::Result<()> {
            assert!(start);
            self.signals.send("poll").await.unwrap();
            Ok(())
        }
    }

    #[tokio::test(start_paused = true)]
    async fn safety_poll_owed_page_collapses_ticks_and_resumes_cadence() {
        let (input, input_rx) = mpsc::channel(8);
        let (wake, wake_rx) = mpsc::channel(1);
        let (signals, mut signal_rx) = mpsc::channel(8);
        let gate = Arc::new(tokio::sync::Semaphore::new(0));
        let (handle, _outbound) = ConnectionHandle::channel(0);
        let (activity, _activity_rx) = watch::channel(Instant::now());
        let (expiry, _expiry_rx) = watch::channel(None);
        let worker_gate = Arc::clone(&gate);
        let task = tokio::spawn(async move {
            let mut source = Source(input_rx);
            let mut handler = HeldPageHandler {
                wake: wake_rx,
                signals,
                gate: worker_gate,
            };
            read_frames(&mut source, &mut handler, &handle, activity, expiry).await
        });
        wake.send(()).await.unwrap();
        assert_eq!(signal_rx.recv().await, Some("page"));
        tokio::time::advance(Duration::from_secs(46)).await;
        assert!(signal_rx.try_recv().is_err());
        gate.add_permits(1);
        tokio::task::yield_now().await;
        assert_eq!(signal_rx.try_recv().unwrap(), "poll");
        assert!(signal_rx.try_recv().is_err());
        tokio::time::advance(Duration::from_secs(4)).await;
        tokio::task::yield_now().await;
        assert_eq!(signal_rx.try_recv().unwrap(), "poll");
        assert!(signal_rx.try_recv().is_err());
        input.send(WsFrame::Close(None)).await.unwrap();
        assert!(matches!(
            task.await.unwrap().unwrap(),
            ReadExit::PeerClose(None)
        ));
    }

    #[tokio::test(start_paused = true)]
    async fn safety_poll_cadence_keeps_phase_across_inbound_frames() {
        let (input, input_rx) = mpsc::channel(8);
        let (signals, mut signal_rx) = mpsc::channel(8);
        let (handle, _outbound) = ConnectionHandle::channel(0);
        let (activity, activity_rx) = watch::channel(Instant::now());
        let (expiry, _expiry_rx) = watch::channel(None);
        let started = Instant::now();
        let task = tokio::spawn(async move {
            read_frames(
                &mut Source(input_rx),
                &mut Handler(signals),
                &handle,
                activity,
                expiry,
            )
            .await
        });
        input.send(WsFrame::Text("hello".into())).await.unwrap();
        assert_eq!(signal_rx.recv().await, Some("frame"));
        tokio::time::advance(Duration::from_secs(4)).await;
        assert!(signal_rx.try_recv().is_err());
        input.send(WsFrame::Text("hello".into())).await.unwrap();
        assert_eq!(signal_rx.recv().await, Some("frame"));
        assert_eq!(*activity_rx.borrow(), started + Duration::from_secs(4));
        tokio::time::advance(Duration::from_nanos(999_999_999)).await;
        tokio::task::yield_now().await;
        assert!(signal_rx.try_recv().is_err());
        tokio::time::advance(Duration::from_nanos(1)).await;
        tokio::task::yield_now().await;
        assert_eq!(signal_rx.try_recv().unwrap(), "poll");
        assert_eq!(*activity_rx.borrow(), started + Duration::from_secs(4));
        tokio::time::advance(Duration::from_secs(14)).await;
        assert!(signal_rx.try_recv().is_err());
        input.send(WsFrame::Text("hello".into())).await.unwrap();
        assert_eq!(signal_rx.recv().await, Some("frame"));
        tokio::time::advance(Duration::from_nanos(999_999_999)).await;
        tokio::task::yield_now().await;
        assert!(signal_rx.try_recv().is_err());
        tokio::time::advance(Duration::from_nanos(1)).await;
        tokio::task::yield_now().await;
        assert_eq!(signal_rx.try_recv().unwrap(), "poll");
        assert!(signal_rx.try_recv().is_err());
        input.send(WsFrame::Close(None)).await.unwrap();
        assert!(matches!(
            task.await.unwrap().unwrap(),
            ReadExit::PeerClose(None)
        ));
    }
}
