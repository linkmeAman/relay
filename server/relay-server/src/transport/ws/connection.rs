use super::registry::{ConnectionHandle, ConnectionIdentity, ConnectionRegistry, Registration};
use relay_protocol::CloseCode;
use std::{future::Future, io, time::Duration};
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
    fn close(&mut self, code: CloseCode) -> impl Future<Output = io::Result<()>> + Send;
}

/// Handles text frames serially and optionally queues a reply; routing belongs to the caller.
pub trait InboundHandler: Send + 'static {
    fn handle(&mut self, text: String) -> impl Future<Output = io::Result<Option<WsFrame>>> + Send;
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
    let (handle, outbound) = ConnectionHandle::channel();
    registry.register(identity, handle.clone());
    // Capture the guard before spawning so abort-before-first-poll also unregisters.
    let registration = Registration {
        registry,
        identity,
        handle: handle.clone(),
    };
    let task_handle = handle.clone();
    tasks.spawn(async move {
        let _registration = registration;
        run(source, sink, handler, outbound, task_handle, drain).await
    });
    handle
}

async fn run<S: FrameSource, T: FrameSink, H: InboundHandler>(
    mut source: S,
    mut sink: T,
    mut handler: H,
    outbound: mpsc::Receiver<WsFrame>,
    handle: ConnectionHandle,
    drain: CancellationToken,
) -> io::Result<()> {
    let (activity, last_activity) = watch::channel(Instant::now());
    tokio::select! {
        biased;
        _ = drain.cancelled() => sink.close(CloseCode::ServerDraining).await,
        _ = handle.revoke.cancelled() => sink.close(CloseCode::SessionRevoked).await,
        _ = handle.overflow.cancelled() => sink.close(CloseCode::SlowConsumer).await,
        _ = idle(last_activity) => sink.send(WsFrame::Close(Some(1000))).await,
        result = read_frames(&mut source, &mut handler, &handle, activity) => {
            if handle.overflow.is_cancelled() {
                return sink.close(CloseCode::SlowConsumer).await;
            }
            if let Some(close) = result? {
                sink.send(close).await?;
            }
            Ok(())
        }
        result = write_frames(&mut sink, outbound) => result,
    }
}

async fn read_frames<S: FrameSource, H: InboundHandler>(
    source: &mut S,
    handler: &mut H,
    handle: &ConnectionHandle,
    activity: watch::Sender<Instant>,
) -> io::Result<Option<WsFrame>> {
    while let Some(frame) = source.next().await? {
        activity.send_replace(Instant::now());
        let reply = match frame {
            WsFrame::Text(text) => handler.handle(text).await?,
            WsFrame::Ping(data) => Some(WsFrame::Pong(data)),
            WsFrame::Pong(_) => None,
            WsFrame::Close(code) => return Ok(Some(WsFrame::Close(code))),
        };
        if let Some(reply) = reply {
            handle.try_send(reply).map_err(|_| {
                io::Error::new(io::ErrorKind::BrokenPipe, "outbound queue unavailable")
            })?;
        }
    }
    Ok(None)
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
