//! WebSocket transport client (`ADR-017`, `ADR-025`, `CE-040`, `CE-043`, `CE-045`, `CE-046`, `CE-048`).

use std::borrow::Cow;
use std::sync::{
    Arc, OnceLock,
    atomic::{AtomicBool, Ordering},
};
use std::time::Duration;

use futures_util::{Sink, SinkExt, Stream, StreamExt};
use relay_protocol::{
    AuthRefresh, CloseCode, ConversationRead, Envelope, ErrorFrame, Event, FrameType,
    MessageAccepted, MessageSend, PROTOCOL_VERSION, SyncAck, SyncCaughtUp, SyncHello,
    SyncResetRequired, http::paths, limits,
};
use reqwest::Url;
use serde::{Deserialize, Serialize};
use tokio::{
    sync::{mpsc, watch},
    task::JoinSet,
    time::{Instant, MissedTickBehavior, interval_at, sleep_until, timeout},
};
use tokio_tungstenite::{
    Connector, connect_async_tls_with_config,
    tungstenite::{
        self, Bytes, Message,
        client::IntoClientRequest,
        handshake::client::Request,
        http::{HeaderValue, header::AUTHORIZATION},
        protocol::{CloseFrame, WebSocketConfig, frame::coding::CloseCode as WsCloseCode},
    },
};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

/// Client heartbeat ping cadence (`PRO-026`, `CE-045`).
pub const HEARTBEAT_INTERVAL: Duration = Duration::from_secs(20);
/// Maximum silence without any received frame before declaring connection dead (`PRO-027`, `CE-045`).
pub const DEAD_CONNECTION_TIMEOUT: Duration = Duration::from_secs(45);

/// Heartbeat and silence-timeout configuration for [`WsClient`] (`CE-045`, `PRO-026`, `PRO-027`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WsTimings {
    /// Interval between outbound WebSocket heartbeat pings (`HEARTBEAT_INTERVAL` by default).
    pub heartbeat_interval: Duration,
    /// Maximum silence without any received frame before declaring the connection dead
    /// (`DEAD_CONNECTION_TIMEOUT` by default).
    pub dead_after: Duration,
}

impl Default for WsTimings {
    fn default() -> Self {
        Self {
            heartbeat_interval: HEARTBEAT_INTERVAL,
            dead_after: DEAD_CONNECTION_TIMEOUT,
        }
    }
}
/// Maximum queued outbound frames per connection (`CE-046`).
pub const OUTBOUND_BUFFER_FRAMES: usize = limits::OUTBOUND_BUFFER_FRAMES;
/// Maximum serialized WebSocket frame size in bytes (`PRO-021`, `CE-046`).
pub const MAX_FRAME_BYTES: usize = limits::MAX_FRAME_BYTES;
/// Maximum `message.send` body size in bytes (`PRO-022`, `CE-046`).
pub const MAX_BODY_BYTES: usize = limits::MAX_BODY_BYTES;

const SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(1);
const INBOUND_SEND_TIMEOUT: Duration = Duration::from_millis(250);
/// Bound on a complete WebSocket upgrade attempt (DNS, TCP, TLS and the HTTP
/// upgrade). On expiry the attempt is canceled and reported as a retryable
/// transport failure (`WsError::Transport`, `ADR-036`).
const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);

/// Redacted WebSocket client error (`SEC-001`, `CE-043`, `CE-045`, `CE-046`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum WsError {
    /// Server closed with `4001` or rejected upgrade with HTTP `401`.
    #[error("WebSocket authentication expired or unauthorized")]
    Unauthorized,
    /// Server closed with `4002` (`CloseCode::SessionRevoked`).
    #[error("WebSocket session revoked")]
    SessionRevoked,
    /// Server closed with `4003` (`CloseCode::ProtocolViolation`): this client's
    /// protocol version is unsupported, so it must stop retrying and ask for an
    /// update (`CE-043`, `PRO-020`, `UID-022`).
    #[error("WebSocket protocol version unsupported")]
    UnsupportedVersion,
    /// Server closed with `4012` (`CloseCode::ConnectionReplaced`): a newer
    /// connection of this device replaced this one. Callers stop automatic
    /// reconnect and keep the credentials (`CE-043`, `PRO-020`, ADR-040).
    #[error("WebSocket connection replaced by a newer connection of this device")]
    Replaced,
    /// Server closed the WebSocket with another close code.
    #[error("WebSocket closed with code {0}")]
    Closed(u16),
    /// Connection closed without a close code.
    #[error("WebSocket connection closed")]
    ConnectionClosed,
    /// No frame received for 45 seconds (`CE-045`, `PRO-027`).
    #[error("WebSocket connection timed out after 45s of silence")]
    Dead,
    /// Frame exceeded 64 KiB or message body exceeded 8 KiB (`CE-046`, `PRO-021`, `PRO-022`).
    #[error("WebSocket frame or message body exceeds protocol limit")]
    FrameTooLarge,
    /// Invalid URL or disallowed plaintext endpoint in release builds (`CE-040`, `CE-048`).
    #[error("invalid WebSocket server URL")]
    InvalidUrl,
    /// Underlying TCP, TLS, or WebSocket transport failure.
    #[error("WebSocket transport error")]
    Transport,
    /// Received malformed JSON or non-text protocol frame.
    #[error("invalid WebSocket protocol frame")]
    Decode,
}

/// Typed frames received from the Relay WebSocket server (`PRO-011`, `CE-038`).
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum ServerFrame {
    /// The server accepted a pending send.
    MessageAccepted {
        /// Request the acknowledgement answers, when the client sent one.
        request_id: Option<Uuid>,
        /// Server-assigned id and sequence for the send.
        payload: MessageAccepted,
    },
    /// The backlog finished and the server reported its current head.
    SyncCaughtUp {
        /// Request the caught-up answers, when the client sent one.
        request_id: Option<Uuid>,
        /// Confirmation carrying the server's head position.
        payload: SyncCaughtUp,
    },
    /// The cursor predates retention, so the client must replace its snapshot.
    SyncResetRequired {
        /// Request that triggered the reset, when the client sent one.
        request_id: Option<Uuid>,
        /// Reset notice carrying the head the new snapshot must start from.
        payload: SyncResetRequired,
    },
    /// A committed event for this user's cursor stream.
    Event(Event),
    /// The server rejected a frame or a send.
    Error {
        /// Request the error answers, when the client sent one.
        request_id: Option<Uuid>,
        /// Catalogued code, retryability and message.
        payload: ErrorFrame,
    },
    /// Unknown or unhandled frame type tolerated for forward compatibility (`CE-038`).
    Unknown {
        /// Wire frame type the client does not model yet.
        frame_type: FrameType,
    },
}

enum OutboundCommand {
    Text(String),
    Close,
}

enum NextWrite {
    Frame(Message),
    Close,
}

#[derive(Deserialize)]
struct RawEnvelope {
    version: u16,
    #[serde(rename = "type")]
    frame_type: FrameType,
    #[serde(default)]
    request_id: Option<Uuid>,
    payload: serde_json::Value,
}

/// Minimal projection read on a version mismatch (`PRO-016`): only the
/// envelope `type` and `payload.code` are read, nothing else, so a future
/// server's `unsupported_version` error can be recognised by an older
/// client whose strict decoder would otherwise reject the whole frame.
#[derive(Deserialize)]
struct MismatchedUnsupportedVersion<'a> {
    version: u16,
    #[serde(rename = "type")]
    frame_type: Cow<'a, str>,
    #[serde(borrow)]
    payload: MismatchedUnsupportedVersionPayload<'a>,
}

#[derive(Deserialize)]
struct MismatchedUnsupportedVersionPayload<'a> {
    code: Cow<'a, str>,
}

/// WebSocket transport entrypoint (`ADR-017`, `CE-040`).
pub struct WsClient;

impl WsClient {
    /// Connect to `/v1/ws` using `Authorization: Bearer <access_token>` on the HTTP upgrade
    /// and the default [`WsTimings`] (`CE-045`).
    ///
    /// Spawns a single connection driver task tracked in a `JoinSet` with a `CancellationToken`
    /// (`CE-007`) and enforces `MAX_FRAME_BYTES` on the WebSocket stream (`CE-046`).
    pub async fn connect(
        base_url: &str,
        access_token: &str,
    ) -> Result<(WsSender, WsReceiver), WsError> {
        Self::connect_with_timings(base_url, access_token, WsTimings::default()).await
    }

    /// Connect to `/v1/ws` using `Authorization: Bearer <access_token>` on the HTTP upgrade
    /// and explicit heartbeat/silence timings (`CE-045`).
    ///
    /// The complete upgrade attempt (DNS, TCP, TLS and the HTTP upgrade) is bounded by
    /// `CONNECT_TIMEOUT`; a stalled attempt fails with `WsError::Transport` (`ADR-036`).
    ///
    /// Spawns a single connection driver task tracked in a `JoinSet` with a `CancellationToken`
    /// (`CE-007`) and enforces `MAX_FRAME_BYTES` on the WebSocket stream (`CE-046`).
    pub async fn connect_with_timings(
        base_url: &str,
        access_token: &str,
        timings: WsTimings,
    ) -> Result<(WsSender, WsReceiver), WsError> {
        crate::ensure_rustls_provider();
        let request = build_ws_request(base_url, access_token)?;
        let mut config = WebSocketConfig::default();
        config.max_message_size = Some(MAX_FRAME_BYTES);
        config.max_frame_size = Some(MAX_FRAME_BYTES);

        let (ws_stream, _) = match timeout(
            CONNECT_TIMEOUT,
            connect_async_tls_with_config(
                request,
                Some(config),
                false,
                // The same bundled roots as HTTP (`ADR-033` §1, `CE-048`).
                Some(Connector::Rustls(crate::tls_config())),
            ),
        )
        .await
        {
            Ok(result) => result.map_err(map_connect_error)?,
            // A stalled DNS/TCP/TLS/upgrade attempt is a retryable transport
            // failure (`ADR-036`).
            Err(_) => return Err(WsError::Transport),
        };

        let (outbound_tx, outbound_rx) = mpsc::channel(OUTBOUND_BUFFER_FRAMES);
        let (inbound_tx, inbound_rx) = mpsc::channel(OUTBOUND_BUFFER_FRAMES);
        let terminal_slot = Arc::new(TerminalSlot::default());
        let cancel = CancellationToken::new();
        let mut tasks = JoinSet::new();
        let driver_cancel = cancel.clone();
        let driver_slot = Arc::clone(&terminal_slot);

        tasks.spawn(async move {
            run_connection(
                ws_stream,
                outbound_rx,
                inbound_tx,
                driver_slot,
                driver_cancel,
                timings,
            )
            .await;
        });

        Ok((
            WsSender {
                outbound_tx,
                cancel: cancel.clone(),
            },
            WsReceiver {
                inbound_rx,
                terminal_slot,
                cancel,
                tasks,
            },
        ))
    }
}

/// Cloneable sender handle for typed outbound protocol frames (`CE-046`).
#[derive(Clone)]
pub struct WsSender {
    outbound_tx: mpsc::Sender<OutboundCommand>,
    cancel: CancellationToken,
}

impl WsSender {
    /// Validate body and frame limits, then enqueue a `message.send` envelope (`CE-046`).
    pub async fn send_message(&self, payload: MessageSend) -> Result<Uuid, WsError> {
        if payload.body.len() > MAX_BODY_BYTES {
            return Err(WsError::FrameTooLarge);
        }
        self.send_frame(FrameType::MessageSend, payload).await
    }

    /// Enqueue a `sync.hello` envelope (`PRO-034`).
    pub async fn send_sync_hello(&self, payload: SyncHello) -> Result<Uuid, WsError> {
        self.send_frame(FrameType::SyncHello, payload).await
    }

    /// Enqueue a `sync.ack` envelope (`PRO-036`).
    pub async fn send_sync_ack(&self, payload: SyncAck) -> Result<Uuid, WsError> {
        self.send_frame(FrameType::SyncAck, payload).await
    }

    /// Enqueue an in-band `auth.refresh` envelope (`PRO-032`, `CE-041`).
    pub async fn send_auth_refresh(&self, payload: AuthRefresh) -> Result<Uuid, WsError> {
        self.send_frame(FrameType::AuthRefresh, payload).await
    }

    /// Enqueue a `conversation.read` envelope (`PRO-040`).
    pub async fn send_conversation_read(&self, payload: ConversationRead) -> Result<Uuid, WsError> {
        self.send_frame(FrameType::ConversationRead, payload).await
    }

    /// Request a graceful WebSocket close.
    pub async fn close(&self) -> Result<(), WsError> {
        if self.outbound_tx.send(OutboundCommand::Close).await.is_err() {
            self.cancel.cancel();
        }
        Ok(())
    }

    async fn send_frame<P: Serialize>(
        &self,
        frame_type: FrameType,
        payload: P,
    ) -> Result<Uuid, WsError> {
        let request_id = Uuid::now_v7();
        let envelope = Envelope {
            version: PROTOCOL_VERSION,
            frame_type,
            request_id: Some(request_id),
            payload,
        };
        let text = serde_json::to_string(&envelope).map_err(|_| WsError::Decode)?;
        if text.len() > MAX_FRAME_BYTES {
            return Err(WsError::FrameTooLarge);
        }
        self.outbound_tx
            .send(OutboundCommand::Text(text))
            .await
            .map_err(|_| WsError::ConnectionClosed)?;
        Ok(request_id)
    }
}

/// Write-once, read-once fallback for a terminal error that could not be queued
/// on `inbound_tx` within `INBOUND_SEND_TIMEOUT`.
///
/// The connection task stores the error before dropping `inbound_tx`, so `recv`
/// observes it after draining all queued frames without repeating it (`CE-043`).
#[derive(Default)]
struct TerminalSlot {
    error: OnceLock<WsError>,
    taken: AtomicBool,
}

impl TerminalSlot {
    fn store(&self, err: WsError) {
        let _ = self.error.set(err);
    }

    fn take(&self) -> Option<WsError> {
        if self.taken.swap(true, Ordering::AcqRel) {
            return None;
        }
        self.error.get().copied()
    }
}

/// Receiver handle owning the tracked WebSocket connection task (`CE-007`).
pub struct WsReceiver {
    inbound_rx: mpsc::Receiver<Result<ServerFrame, WsError>>,
    terminal_slot: Arc<TerminalSlot>,
    cancel: CancellationToken,
    tasks: JoinSet<()>,
}

impl WsReceiver {
    /// Receive the next decoded server frame or terminal connection error.
    pub async fn recv(&mut self) -> Result<ServerFrame, WsError> {
        match self.inbound_rx.recv().await {
            Some(item) => item,
            None => Err(self
                .terminal_slot
                .take()
                .unwrap_or(WsError::ConnectionClosed)),
        }
    }

    /// Cancel and drain the tracked connection task (`CE-007`).
    pub async fn close(mut self) {
        self.cancel.cancel();
        while self.tasks.join_next().await.is_some() {}
    }
}

impl Drop for WsReceiver {
    fn drop(&mut self) {
        self.cancel.cancel();
    }
}

async fn send_terminal_error(
    inbound_tx: &mpsc::Sender<Result<ServerFrame, WsError>>,
    terminal_slot: &TerminalSlot,
    cancel: &CancellationToken,
    err: WsError,
) {
    tokio::select! {
        biased;
        _ = cancel.cancelled() => {}
        res = timeout(INBOUND_SEND_TIMEOUT, inbound_tx.send(Err(err))) => {
            if res.is_err() {
                terminal_slot.store(err);
            }
        }
    }
}

fn is_typed_close(err: WsError) -> bool {
    matches!(
        err,
        WsError::Unauthorized
            | WsError::SessionRevoked
            | WsError::UnsupportedVersion
            | WsError::Replaced
            | WsError::Closed(_)
    )
}

async fn run_connection<S>(
    ws_stream: S,
    mut outbound_rx: mpsc::Receiver<OutboundCommand>,
    inbound_tx: mpsc::Sender<Result<ServerFrame, WsError>>,
    terminal_slot: Arc<TerminalSlot>,
    cancel: CancellationToken,
    timings: WsTimings,
) where
    S: Stream<Item = Result<Message, tungstenite::Error>>
        + Sink<Message, Error = tungstenite::Error>
        + Unpin,
{
    let (mut sink, mut stream) = ws_stream.split();
    let (activity, last_activity) = watch::channel(Instant::now());

    // Keep the read future pinned across a write failure so an already-read frame
    // awaiting inbound queue space is not discarded (`CE-043`).
    let read = read_loop(&mut stream, &inbound_tx, &activity);
    let silence = wait_for_silence(last_activity, timings.dead_after);
    tokio::pin!(read, silence);

    enum FirstPhase {
        Cancelled,
        Silent,
        Done,
        WriteFailed(WsError),
    }

    let phase = {
        let write = write_loop(&mut sink, &mut outbound_rx, timings.heartbeat_interval);
        tokio::select! {
            biased;
            _ = cancel.cancelled() => FirstPhase::Cancelled,
            _ = &mut silence => FirstPhase::Silent,
            res = &mut read => {
                if let Err(err) = res {
                    send_terminal_error(&inbound_tx, &terminal_slot, &cancel, err).await;
                }
                FirstPhase::Done
            }
            res = write => match res {
                Ok(()) => FirstPhase::Done,
                Err(err) => FirstPhase::WriteFailed(err),
            },
        }
    };

    let write_err = match phase {
        FirstPhase::Cancelled => {
            let _ = tokio::time::timeout(SHUTDOWN_TIMEOUT, sink.close()).await;
            return;
        }
        FirstPhase::Silent => {
            send_terminal_error(&inbound_tx, &terminal_slot, &cancel, WsError::Dead).await;
            let _ = tokio::time::timeout(SHUTDOWN_TIMEOUT, sink.close()).await;
            cancel.cancel();
            return;
        }
        FirstPhase::Done => {
            cancel.cancel();
            return;
        }
        FirstPhase::WriteFailed(err) => err,
    };

    // Close and drain outbound commands immediately so pending and later sends unblock
    // with `ConnectionClosed` while the bounded read continues.
    outbound_rx.close();
    while outbound_rx.try_recv().is_ok() {}

    let deadline = tokio::time::sleep(SHUTDOWN_TIMEOUT);
    tokio::pin!(deadline);
    let terminal = tokio::select! {
        biased;
        // Write side already failed; return at once and drop the socket without awaiting sink.close().
        _ = cancel.cancelled() => return,
        _ = &mut deadline => write_err,
        res = &mut read => match res {
            Err(err) if is_typed_close(err) => err,
            Err(_) | Ok(()) => write_err,
        }
    };
    send_terminal_error(&inbound_tx, &terminal_slot, &cancel, terminal).await;
    cancel.cancel();
}

async fn read_loop<S>(
    stream: &mut S,
    inbound_tx: &mpsc::Sender<Result<ServerFrame, WsError>>,
    activity: &watch::Sender<Instant>,
) -> Result<(), WsError>
where
    S: Stream<Item = Result<Message, tungstenite::Error>> + Unpin,
{
    while let Some(item) = stream.next().await {
        let msg = item.map_err(|err| match err {
            tungstenite::Error::Capacity(_) => WsError::FrameTooLarge,
            tungstenite::Error::ConnectionClosed | tungstenite::Error::AlreadyClosed => {
                WsError::ConnectionClosed
            }
            _ => WsError::Transport,
        })?;
        activity.send_replace(Instant::now());
        match msg {
            Message::Text(text) => match decode_server_frame(text.as_str()) {
                Ok(frame) => {
                    if inbound_tx.send(Ok(frame)).await.is_err() {
                        return Ok(());
                    }
                }
                // `PRO-016`: a mismatched-version `unsupported_version`
                // error is sent immediately before close 4003. Swallow
                // only that frame and keep reading so the close maps to
                // `WsError::UnsupportedVersion` (`PRO-020`, `CE-043`).
                // Every other mismatched frame falls through to the
                // strict decoder's `Decode` rejection, exactly as before.
                Err(WsError::Decode) if is_mismatched_unsupported_version(text.as_str()) => {
                    continue;
                }
                Err(err) => return Err(err),
            },
            Message::Ping(_) | Message::Pong(_) => {}
            Message::Binary(_) | Message::Frame(_) => return Err(WsError::Decode),
            Message::Close(frame) => return Err(map_close_frame(frame)),
        }
    }
    Err(WsError::ConnectionClosed)
}

async fn write_loop<S>(
    sink: &mut S,
    outbound_rx: &mut mpsc::Receiver<OutboundCommand>,
    heartbeat_interval: Duration,
) -> Result<(), WsError>
where
    S: Sink<Message, Error = tungstenite::Error> + Unpin,
{
    let mut heartbeat = interval_at(Instant::now() + heartbeat_interval, heartbeat_interval);
    heartbeat.set_missed_tick_behavior(MissedTickBehavior::Skip);
    let mut outbound_open = true;

    loop {
        let next = tokio::select! {
            _ = heartbeat.tick() => NextWrite::Frame(Message::Ping(Bytes::new())),
            cmd = outbound_rx.recv(), if outbound_open => match cmd {
                Some(OutboundCommand::Text(text)) => NextWrite::Frame(Message::Text(text.into())),
                Some(OutboundCommand::Close) => NextWrite::Close,
                None => {
                    // Keep the socket alive for reads even if the caller dropped WsSender.
                    outbound_open = false;
                    continue;
                }
            }
        };

        match next {
            NextWrite::Frame(msg) => sink.send(msg).await.map_err(|_| WsError::Transport)?,
            NextWrite::Close => {
                let _ = sink
                    .send(Message::Close(Some(CloseFrame {
                        code: WsCloseCode::Normal,
                        reason: Default::default(),
                    })))
                    .await;
                let _ = sink.flush().await;
                return Ok(());
            }
        }
    }
}

async fn wait_for_silence(mut last_activity: watch::Receiver<Instant>, dead_after: Duration) {
    loop {
        let deadline = *last_activity.borrow_and_update() + dead_after;
        tokio::select! {
            biased;
            changed = last_activity.changed() => {
                if changed.is_err() {
                    return;
                }
            }
            _ = sleep_until(deadline) => return,
        }
    }
}

fn build_ws_request(base_url: &str, access_token: &str) -> Result<Request, WsError> {
    build_ws_request_with_tls_policy(base_url, access_token, !cfg!(debug_assertions))
}

fn build_ws_request_with_tls_policy(
    base_url: &str,
    access_token: &str,
    require_tls_non_local: bool,
) -> Result<Request, WsError> {
    if access_token.is_empty() {
        return Err(WsError::Unauthorized);
    }
    let mut url = Url::parse(base_url).map_err(|_| WsError::InvalidUrl)?;
    let Some(host) = url.host_str() else {
        return Err(WsError::InvalidUrl);
    };
    if !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
        || !matches!(url.path(), "/" | paths::WS)
    {
        return Err(WsError::InvalidUrl);
    }

    let ws_scheme = match url.scheme() {
        "http" | "ws" => "ws",
        "https" | "wss" => "wss",
        _ => return Err(WsError::InvalidUrl),
    };
    if require_tls_non_local && ws_scheme != "wss" && !is_loopback_host(host) {
        return Err(WsError::InvalidUrl);
    }

    url.set_scheme(ws_scheme).map_err(|_| WsError::InvalidUrl)?;
    url.set_path(paths::WS);

    let mut request = url
        .as_str()
        .into_client_request()
        .map_err(|_| WsError::InvalidUrl)?;
    let header_value = HeaderValue::from_str(&format!("Bearer {access_token}"))
        .map_err(|_| WsError::Unauthorized)?;
    request.headers_mut().insert(AUTHORIZATION, header_value);
    Ok(request)
}

fn is_loopback_host(host: &str) -> bool {
    matches!(host, "127.0.0.1" | "::1" | "[::1]" | "localhost")
}

fn map_connect_error(err: tungstenite::Error) -> WsError {
    match err {
        tungstenite::Error::Http(resp) if resp.status().as_u16() == 401 => WsError::Unauthorized,
        tungstenite::Error::Capacity(_) => WsError::FrameTooLarge,
        _ => WsError::Transport,
    }
}

fn map_close_frame(frame: Option<CloseFrame>) -> WsError {
    match frame {
        Some(cf) => {
            let code = u16::from(cf.code);
            if code == CloseCode::Unauthorized.as_u16() {
                WsError::Unauthorized
            } else if code == CloseCode::SessionRevoked.as_u16() {
                WsError::SessionRevoked
            } else if code == CloseCode::ProtocolViolation.as_u16() {
                WsError::UnsupportedVersion
            } else if code == CloseCode::ConnectionReplaced.as_u16() {
                WsError::Replaced
            } else {
                WsError::Closed(code)
            }
        }
        None => WsError::ConnectionClosed,
    }
}

fn is_mismatched_unsupported_version(text: &str) -> bool {
    let Ok(frame) = serde_json::from_str::<MismatchedUnsupportedVersion>(text) else {
        return false;
    };
    frame.version != PROTOCOL_VERSION
        && frame.frame_type == "error"
        && frame.payload.code == "unsupported_version"
}

fn decode_server_frame(text: &str) -> Result<ServerFrame, WsError> {
    if text.len() > MAX_FRAME_BYTES {
        return Err(WsError::FrameTooLarge);
    }
    let raw: RawEnvelope = serde_json::from_str(text).map_err(|_| WsError::Decode)?;
    if raw.version != PROTOCOL_VERSION {
        return Err(WsError::Decode);
    }
    match raw.frame_type {
        FrameType::MessageAccepted => {
            let payload = serde_json::from_value(raw.payload).map_err(|_| WsError::Decode)?;
            Ok(ServerFrame::MessageAccepted {
                request_id: raw.request_id,
                payload,
            })
        }
        FrameType::SyncCaughtUp => {
            let payload = serde_json::from_value(raw.payload).map_err(|_| WsError::Decode)?;
            Ok(ServerFrame::SyncCaughtUp {
                request_id: raw.request_id,
                payload,
            })
        }
        FrameType::SyncResetRequired => {
            let payload = serde_json::from_value(raw.payload).map_err(|_| WsError::Decode)?;
            Ok(ServerFrame::SyncResetRequired {
                request_id: raw.request_id,
                payload,
            })
        }
        FrameType::Event => {
            let payload = serde_json::from_value(raw.payload).map_err(|_| WsError::Decode)?;
            Ok(ServerFrame::Event(payload))
        }
        FrameType::Error => {
            let payload = serde_json::from_value(raw.payload).map_err(|_| WsError::Decode)?;
            Ok(ServerFrame::Error {
                request_id: raw.request_id,
                payload,
            })
        }
        other => Ok(ServerFrame::Unknown { frame_type: other }),
    }
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::type_complexity
)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn request_builder_maps_schemes_sets_bearer_and_rejects_query_tokens() {
        let req =
            build_ws_request_with_tls_policy("https://relay.example.test", "secret", true).unwrap();
        assert_eq!(req.uri().to_string(), "wss://relay.example.test/v1/ws");
        assert_eq!(
            req.headers().get(AUTHORIZATION).unwrap().to_str().unwrap(),
            "Bearer secret"
        );

        let local = build_ws_request_with_tls_policy("http://127.0.0.1:8080/v1/ws", "secret", true)
            .unwrap();
        assert_eq!(local.uri().to_string(), "ws://127.0.0.1:8080/v1/ws");

        assert_eq!(
            build_ws_request_with_tls_policy("http://relay.example.test", "secret", true)
                .unwrap_err(),
            WsError::InvalidUrl
        );
        assert_eq!(
            build_ws_request_with_tls_policy("ws://127.0.0.1:8080?token=secret", "secret", false)
                .unwrap_err(),
            WsError::InvalidUrl
        );
        assert_eq!(
            build_ws_request_with_tls_policy("ws://127.0.0.1:8080", "", false).unwrap_err(),
            WsError::Unauthorized
        );
    }

    #[test]
    fn decoder_enforces_frame_limit_version_and_tolerant_parsing() {
        let oversized = "a".repeat(MAX_FRAME_BYTES + 1);
        assert_eq!(decode_server_frame(&oversized), Err(WsError::FrameTooLarge));

        let bad_version = json!({
            "version": 99,
            "type": "sync.caught_up",
            "payload": { "head": 1 }
        })
        .to_string();
        assert_eq!(decode_server_frame(&bad_version), Err(WsError::Decode));

        let unknown = json!({
            "version": 1,
            "type": "future.type",
            "extra": 123,
            "payload": { "secret_body": "never-logged" }
        })
        .to_string();
        let decoded = decode_server_frame(&unknown).unwrap();
        assert_eq!(
            decoded,
            ServerFrame::Unknown {
                frame_type: FrameType::Unknown
            }
        );
        assert!(!format!("{decoded:?}").contains("never-logged"));
    }

    #[test]
    fn mismatched_unsupported_version_peek_is_narrow() {
        // The one accepted mismatch (`PRO-016`): a future-version error
        // envelope whose code is exactly `unsupported_version`. No other
        // fields are read, so message/retryable may be absent or junk.
        let accepted = json!({
            "version": 2,
            "type": "error",
            "payload": { "code": "unsupported_version" }
        })
        .to_string();
        assert!(is_mismatched_unsupported_version(&accepted));

        for rejected in [
            // Another type, even carrying the code.
            json!({ "version": 2, "type": "sync.caught_up",
                    "payload": { "code": "unsupported_version" } })
            .to_string(),
            // An error envelope with any other code.
            json!({ "version": 2, "type": "error",
                    "payload": { "code": "internal" } })
            .to_string(),
            // Code matching is exact.
            json!({ "version": 2, "type": "error",
                    "payload": { "code": "Unsupported_Version" } })
            .to_string(),
            json!({ "version": 2, "type": "ERROR",
                    "payload": { "code": "unsupported_version" } })
            .to_string(),
            // Missing code.
            json!({ "version": 2, "type": "error", "payload": {} }).to_string(),
            // Matching version is not a mismatch; the strict decoder owns it.
            json!({ "version": 1, "type": "error",
                    "payload": { "code": "unsupported_version" } })
            .to_string(),
            "not json".to_string(),
        ] {
            assert!(
                !is_mismatched_unsupported_version(&rejected),
                "must stay rejected: {rejected}"
            );
            assert_eq!(decode_server_frame(&rejected), Err(WsError::Decode));
        }
    }

    #[test]
    fn mismatched_unsupported_version_peek_accepts_json_escapes() {
        // Serde cannot borrow a `&str` out of JSON that contains escapes; the
        // projection must still recognise the same frame after unescaping.
        let escaped_type =
            r#"{"version":2,"type":"err\u006fr","payload":{"code":"unsupported_version"}}"#;
        let escaped_code =
            r#"{"version":2,"type":"error","payload":{"code":"unsupported_vers\u0069on"}}"#;
        for escaped in [escaped_type, escaped_code] {
            assert!(is_mismatched_unsupported_version(escaped));
            assert_eq!(decode_server_frame(escaped), Err(WsError::Decode));
        }
    }

    #[test]
    fn close_code_mapping_covers_4001_4002_4003_and_other_codes() {
        assert_eq!(
            map_close_frame(Some(CloseFrame {
                code: WsCloseCode::from(4001),
                reason: Default::default(),
            })),
            WsError::Unauthorized
        );
        assert_eq!(
            map_close_frame(Some(CloseFrame {
                code: WsCloseCode::from(4002),
                reason: Default::default(),
            })),
            WsError::SessionRevoked
        );
        assert_eq!(
            map_close_frame(Some(CloseFrame {
                code: WsCloseCode::from(4003),
                reason: Default::default(),
            })),
            WsError::UnsupportedVersion
        );
        assert_eq!(
            map_close_frame(Some(CloseFrame {
                code: WsCloseCode::from(4008),
                reason: Default::default(),
            })),
            WsError::Closed(4008)
        );
        assert_eq!(map_close_frame(None), WsError::ConnectionClosed);
    }

    /// ADR-040: `4012` is a typed replacement, never a generic `Closed(4012)` that
    /// callers would retry, and never the `4002` sign-out.
    #[test]
    fn close_code_4012_maps_to_replaced() {
        let replaced = map_close_frame(Some(CloseFrame {
            code: WsCloseCode::from(4012),
            reason: Default::default(),
        }));
        assert_eq!(replaced, WsError::Replaced);
        assert_ne!(replaced, WsError::SessionRevoked);
        assert_ne!(replaced, WsError::Closed(4012));
    }

    #[test]
    fn ws_timings_default_matches_ce_045_constants() {
        let timings = WsTimings::default();
        assert_eq!(HEARTBEAT_INTERVAL, Duration::from_secs(20));
        assert_eq!(DEAD_CONNECTION_TIMEOUT, Duration::from_secs(45));
        assert_eq!(timings.heartbeat_interval, HEARTBEAT_INTERVAL);
        assert_eq!(timings.dead_after, DEAD_CONNECTION_TIMEOUT);
    }

    #[tokio::test]
    async fn outbound_queue_is_bounded_to_256_and_limits_match_protocol() {
        assert_eq!(OUTBOUND_BUFFER_FRAMES, 256);
        assert_eq!(MAX_FRAME_BYTES, 65_536);
        assert_eq!(MAX_BODY_BYTES, 8_192);
        assert_eq!(DEAD_CONNECTION_TIMEOUT, Duration::from_secs(45));

        let (outbound_tx, mut outbound_rx) = mpsc::channel(OUTBOUND_BUFFER_FRAMES);
        let sender = WsSender {
            outbound_tx,
            cancel: CancellationToken::new(),
        };
        assert_eq!(sender.outbound_tx.max_capacity(), 256);

        for _ in 0..OUTBOUND_BUFFER_FRAMES {
            sender
                .send_sync_ack(SyncAck {
                    cursor: relay_domain::EventSeq(1),
                })
                .await
                .unwrap();
        }
        assert!(matches!(
            sender.outbound_tx.try_send(OutboundCommand::Close),
            Err(mpsc::error::TrySendError::Full(_))
        ));
        while outbound_rx.try_recv().is_ok() {}
    }

    use std::{
        collections::VecDeque,
        pin::Pin,
        sync::{
            Arc,
            atomic::{AtomicBool, Ordering},
        },
        task::{Context, Poll, Waker},
    };
    use tokio::sync::oneshot;

    enum MockStep {
        Ready(Result<Message, tungstenite::Error>),
    }

    struct MockInbound {
        steps: VecDeque<MockStep>,
        waker: Option<Waker>,
        closed: bool,
        on_read: Option<mpsc::UnboundedSender<usize>>,
        reads: usize,
    }

    struct MockSinkState {
        fail_writes: bool,
        fail_flush: bool,
        hold_writes: bool,
        stall_close: bool,
        close_called: bool,
        sent: Vec<Message>,
        write_waker: Option<Waker>,
        write_failed: Option<oneshot::Sender<()>>,
        write_started: Option<oneshot::Sender<()>>,
    }

    struct MockWsStream {
        inbound: Arc<std::sync::Mutex<MockInbound>>,
        sink: Arc<std::sync::Mutex<MockSinkState>>,
        on_drop: Option<oneshot::Sender<()>>,
    }

    impl Drop for MockWsStream {
        fn drop(&mut self) {
            if let Some(tx) = self.on_drop.take() {
                let _ = tx.send(());
            }
        }
    }

    impl Stream for MockWsStream {
        type Item = Result<Message, tungstenite::Error>;

        fn poll_next(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
            let mut inner = self.inbound.lock().unwrap();
            match inner.steps.pop_front() {
                Some(MockStep::Ready(item)) => {
                    inner.reads += 1;
                    if let Some(tx) = &inner.on_read {
                        let _ = tx.send(inner.reads);
                    }
                    Poll::Ready(Some(item))
                }
                None => {
                    if inner.closed {
                        return Poll::Ready(None);
                    }
                    inner.waker = Some(cx.waker().clone());
                    Poll::Pending
                }
            }
        }
    }

    impl Sink<Message> for MockWsStream {
        type Error = tungstenite::Error;

        fn poll_ready(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Result<(), Self::Error>> {
            let mut sink = self.sink.lock().unwrap();
            if sink.hold_writes {
                if let Some(tx) = sink.write_started.take() {
                    let _ = tx.send(());
                }
                sink.write_waker = Some(cx.waker().clone());
                return Poll::Pending;
            }
            if sink.fail_writes {
                if let Some(tx) = sink.write_failed.take() {
                    let _ = tx.send(());
                }
                return Poll::Ready(Err(tungstenite::Error::Io(std::io::Error::new(
                    std::io::ErrorKind::BrokenPipe,
                    "write failed",
                ))));
            }
            Poll::Ready(Ok(()))
        }

        fn start_send(self: Pin<&mut Self>, item: Message) -> Result<(), Self::Error> {
            let mut sink = self.sink.lock().unwrap();
            if sink.fail_writes {
                if let Some(tx) = sink.write_failed.take() {
                    let _ = tx.send(());
                }
                return Err(tungstenite::Error::Io(std::io::Error::new(
                    std::io::ErrorKind::BrokenPipe,
                    "write failed",
                )));
            }
            sink.sent.push(item);
            Ok(())
        }

        fn poll_flush(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Result<(), Self::Error>> {
            let mut sink = self.sink.lock().unwrap();
            if sink.hold_writes {
                sink.write_waker = Some(cx.waker().clone());
                return Poll::Pending;
            }
            if sink.fail_writes || sink.fail_flush {
                if let Some(tx) = sink.write_failed.take() {
                    let _ = tx.send(());
                }
                return Poll::Ready(Err(tungstenite::Error::Io(std::io::Error::new(
                    std::io::ErrorKind::BrokenPipe,
                    "write failed",
                ))));
            }
            Poll::Ready(Ok(()))
        }

        fn poll_close(
            self: Pin<&mut Self>,
            _cx: &mut Context<'_>,
        ) -> Poll<Result<(), Self::Error>> {
            let mut sink = self.sink.lock().unwrap();
            sink.close_called = true;
            if sink.stall_close {
                return Poll::Pending;
            }
            Poll::Ready(Ok(()))
        }
    }

    struct MockStreamHandle {
        inbound: Arc<std::sync::Mutex<MockInbound>>,
        sink: Arc<std::sync::Mutex<MockSinkState>>,
    }

    impl MockStreamHandle {
        fn push(&self, item: Result<Message, tungstenite::Error>) {
            let mut inbound = self.inbound.lock().unwrap();
            inbound.steps.push_back(MockStep::Ready(item));
            if let Some(waker) = inbound.waker.take() {
                waker.wake();
            }
        }

        fn fail_writes_now(&self) {
            let mut sink = self.sink.lock().unwrap();
            sink.hold_writes = false;
            sink.fail_writes = true;
            if let Some(waker) = sink.write_waker.take() {
                waker.wake();
            }
        }

        fn fail_flush_now(&self) {
            self.sink.lock().unwrap().fail_flush = true;
        }

        fn stall_close(&self) {
            self.sink.lock().unwrap().stall_close = true;
        }

        fn close_called(&self) -> bool {
            self.sink.lock().unwrap().close_called
        }
    }

    fn event_text(seq: u64) -> Message {
        let frame = json!({
            "version": 1,
            "type": "event",
            "payload": {
                "event_seq": seq,
                "event_type": "message.new",
                "conversation_id": "00000000-0000-0000-0000-000000000010",
                "message_id": "00000000-0000-0000-0000-000000000020",
                "sequence_number": seq
            }
        });
        Message::Text(frame.to_string().into())
    }

    fn close_msg(code: u16) -> Message {
        Message::Close(Some(CloseFrame {
            code: WsCloseCode::from(code),
            reason: Default::default(),
        }))
    }

    fn spawn_mock_connection(
        steps: VecDeque<MockStep>,
        fail_writes: bool,
        hold_writes: bool,
        timings: WsTimings,
    ) -> (
        WsSender,
        WsReceiver,
        MockStreamHandle,
        oneshot::Receiver<()>,
        oneshot::Receiver<()>,
        oneshot::Receiver<()>,
        mpsc::UnboundedReceiver<usize>,
    ) {
        let (drop_tx, drop_rx) = oneshot::channel();
        let (fail_tx, fail_rx) = oneshot::channel();
        let (start_tx, start_rx) = oneshot::channel();
        let (read_tx, read_rx) = mpsc::unbounded_channel();
        let inbound = Arc::new(std::sync::Mutex::new(MockInbound {
            steps,
            waker: None,
            closed: false,
            on_read: Some(read_tx),
            reads: 0,
        }));
        let sink = Arc::new(std::sync::Mutex::new(MockSinkState {
            fail_writes,
            fail_flush: false,
            hold_writes,
            stall_close: false,
            close_called: false,
            sent: Vec::new(),
            write_waker: None,
            write_failed: Some(fail_tx),
            write_started: Some(start_tx),
        }));
        let stream = MockWsStream {
            inbound: inbound.clone(),
            sink: sink.clone(),
            on_drop: Some(drop_tx),
        };
        let (outbound_tx, outbound_rx) = mpsc::channel(OUTBOUND_BUFFER_FRAMES);
        let (inbound_tx, inbound_rx) = mpsc::channel(OUTBOUND_BUFFER_FRAMES);
        let terminal_slot = Arc::new(TerminalSlot::default());
        let cancel = CancellationToken::new();
        let mut tasks = JoinSet::new();
        let driver_cancel = cancel.clone();
        let driver_slot = Arc::clone(&terminal_slot);
        tasks.spawn(async move {
            run_connection(
                stream,
                outbound_rx,
                inbound_tx,
                driver_slot,
                driver_cancel,
                timings,
            )
            .await;
        });
        (
            WsSender {
                outbound_tx,
                cancel: cancel.clone(),
            },
            WsReceiver {
                inbound_rx,
                terminal_slot,
                cancel,
                tasks,
            },
            MockStreamHandle { inbound, sink },
            drop_rx,
            fail_rx,
            start_rx,
            read_rx,
        )
    }

    /// Regression (Part B): when the inbound queue is full and the terminal error
    /// cannot be queued within `INBOUND_SEND_TIMEOUT`, it is stored in the slot
    /// before dropping `inbound_tx`, delivered after the queued frames, and never repeated.
    #[tokio::test(start_paused = true)]
    async fn full_inbound_queue_stores_terminal_error_in_slot_and_delivers_once() {
        let mut steps = VecDeque::new();
        for seq in 1..=OUTBOUND_BUFFER_FRAMES as u64 {
            steps.push_back(MockStep::Ready(Ok(event_text(seq))));
        }
        steps.push_back(MockStep::Ready(Ok(close_msg(4012))));

        let (_sender, mut receiver, _handle, dropped, _, _, _) = spawn_mock_connection(
            steps,
            false,
            false,
            WsTimings {
                heartbeat_interval: Duration::from_secs(60),
                dead_after: Duration::from_secs(120),
            },
        );

        // Wait until the connection task exits (after INBOUND_SEND_TIMEOUT expires).
        tokio::time::timeout(Duration::from_secs(5), dropped)
            .await
            .expect("connection task should exit after INBOUND_SEND_TIMEOUT")
            .unwrap();

        for seq in 1..=OUTBOUND_BUFFER_FRAMES as u64 {
            match receiver.recv().await {
                Ok(ServerFrame::Event(ev)) => assert_eq!(ev.event_seq.0, seq),
                other => panic!("expected event {seq}, got {other:?}"),
            }
        }
        assert_eq!(receiver.recv().await, Err(WsError::Replaced));
        assert_eq!(receiver.recv().await, Err(WsError::ConnectionClosed));
        receiver.close().await;
    }

    /// Regression (Part C): when `write_loop` fails, `read_loop` keeps running within
    /// `SHUTDOWN_TIMEOUT`, queues unread frames in order, and delivers a typed close.
    #[tokio::test(start_paused = true)]
    async fn write_failure_keeps_reading_within_shutdown_timeout_and_delivers_typed_close() {
        let (sender, mut receiver, handle, _dropped, write_failed, _, _) = spawn_mock_connection(
            VecDeque::new(),
            true,
            false,
            WsTimings {
                heartbeat_interval: Duration::from_secs(60),
                dead_after: Duration::from_secs(120),
            },
        );

        sender
            .send_sync_hello(SyncHello {
                cursor: relay_domain::EventSeq(0),
                whole_author_parked: None,
            })
            .await
            .unwrap();
        tokio::time::timeout(Duration::from_secs(1), write_failed)
            .await
            .unwrap()
            .unwrap();

        // Advance half of SHUTDOWN_TIMEOUT, then deliver unread frames and close 4012.
        tokio::time::advance(SHUTDOWN_TIMEOUT / 2).await;
        handle.push(Ok(event_text(1)));
        handle.push(Ok(event_text(2)));
        handle.push(Ok(close_msg(4012)));

        for seq in [1_u64, 2] {
            match receiver.recv().await {
                Ok(ServerFrame::Event(ev)) => assert_eq!(ev.event_seq.0, seq),
                other => panic!("expected event {seq}, got {other:?}"),
            }
        }
        assert_eq!(receiver.recv().await, Err(WsError::Replaced));
        assert_eq!(receiver.recv().await, Err(WsError::ConnectionClosed));
        receiver.close().await;
    }

    /// Regression (reviewer note on Part C): if `read_loop` already read a frame and
    /// is awaiting inbound queue space when `write_loop` fails, preserving the
    /// existing `read_loop` future delivers that in-flight frame and the close.
    #[tokio::test(start_paused = true)]
    async fn write_failure_with_in_flight_read_waiting_for_inbound_space_preserves_frame() {
        let mut steps = VecDeque::new();
        for seq in 1..=(OUTBOUND_BUFFER_FRAMES as u64 + 1) {
            steps.push_back(MockStep::Ready(Ok(event_text(seq))));
        }
        steps.push_back(MockStep::Ready(Ok(close_msg(4012))));

        let (sender, mut receiver, _handle, _dropped, write_failed, _, mut reads) =
            spawn_mock_connection(
                steps,
                true,
                false,
                WsTimings {
                    heartbeat_interval: Duration::from_secs(60),
                    dead_after: Duration::from_secs(120),
                },
            );

        // Wait until frame 257 is read by read_loop (so it is now blocked in inbound_tx.send).
        while let Some(count) = reads.recv().await {
            if count == OUTBOUND_BUFFER_FRAMES + 1 {
                break;
            }
        }
        tokio::task::yield_now().await;

        // Now write fails while frame 257 is held inside the active read_loop future.
        sender
            .send_sync_hello(SyncHello {
                cursor: relay_domain::EventSeq(0),
                whole_author_parked: None,
            })
            .await
            .unwrap();
        tokio::time::timeout(Duration::from_secs(1), write_failed)
            .await
            .unwrap()
            .unwrap();
        tokio::task::yield_now().await;

        for seq in 1..=(OUTBOUND_BUFFER_FRAMES as u64 + 1) {
            match receiver.recv().await {
                Ok(ServerFrame::Event(ev)) => assert_eq!(ev.event_seq.0, seq),
                other => panic!("expected event {seq}, got {other:?}"),
            }
        }
        assert_eq!(receiver.recv().await, Err(WsError::Replaced));
        receiver.close().await;
    }

    /// Regression (Part D1 + C1): when the outbound queue is full at write failure,
    /// `outbound_rx.close()` unblocks any pending sender immediately while the queued
    /// inbound frames and typed close arrive within `SHUTDOWN_TIMEOUT`.
    #[tokio::test(start_paused = true)]
    async fn outbound_queue_full_at_write_failure_unblocks_sender_and_delivers_frames_and_close() {
        let (sender, mut receiver, handle, _dropped, write_failed, write_started, _) =
            spawn_mock_connection(
                VecDeque::new(),
                false,
                true,
                WsTimings {
                    heartbeat_interval: Duration::from_secs(60),
                    dead_after: Duration::from_secs(120),
                },
            );

        // Wait for write_loop to pop 1 command and stall in sink.poll_ready, then fill
        // the 256-slot outbound channel.
        sender
            .send_sync_ack(SyncAck {
                cursor: relay_domain::EventSeq(1),
            })
            .await
            .unwrap();
        tokio::time::timeout(Duration::from_secs(1), write_started)
            .await
            .unwrap()
            .unwrap();
        for seq in 2..=(OUTBOUND_BUFFER_FRAMES as u64 + 1) {
            sender
                .send_sync_ack(SyncAck {
                    cursor: relay_domain::EventSeq(seq),
                })
                .await
                .unwrap();
        }

        // The next send blocks because outbound_tx is full.
        let blocked_done = Arc::new(AtomicBool::new(false));
        let blocked_done_task = blocked_done.clone();
        let sender_clone = sender.clone();
        let blocked = tokio::spawn(async move {
            let res = sender_clone
                .send_sync_ack(SyncAck {
                    cursor: relay_domain::EventSeq(999),
                })
                .await;
            blocked_done_task.store(true, Ordering::SeqCst);
            res
        });
        tokio::task::yield_now().await;
        assert!(!blocked_done.load(Ordering::SeqCst));

        // Fail the write side, then deliver an inbound frame + close 4012 within SHUTDOWN_TIMEOUT.
        handle.fail_writes_now();
        tokio::time::timeout(Duration::from_secs(1), write_failed)
            .await
            .unwrap()
            .unwrap();

        // Blocked sender must unblock immediately with ConnectionClosed without waiting SHUTDOWN_TIMEOUT.
        let send_res = tokio::time::timeout(Duration::from_millis(50), blocked)
            .await
            .expect("blocked sender must unblock immediately on write failure")
            .unwrap();
        assert_eq!(send_res, Err(WsError::ConnectionClosed));

        handle.push(Ok(event_text(1)));
        handle.push(Ok(close_msg(4012)));

        match receiver.recv().await {
            Ok(ServerFrame::Event(ev)) => assert_eq!(ev.event_seq.0, 1),
            other => panic!("expected event 1, got {other:?}"),
        }
        assert_eq!(receiver.recv().await, Err(WsError::Replaced));
        receiver.close().await;
    }

    /// Guard (Part D): write failure without a close gives the original write error
    /// within `SHUTDOWN_TIMEOUT`, and inbound traffic does not renew that deadline.
    #[tokio::test(start_paused = true)]
    async fn write_failure_without_close_gives_original_error_within_shutdown_timeout() {
        let (sender, mut receiver, handle, _dropped, write_failed, _, _) = spawn_mock_connection(
            VecDeque::new(),
            true,
            false,
            WsTimings {
                heartbeat_interval: Duration::from_secs(60),
                dead_after: Duration::from_secs(120),
            },
        );

        sender
            .send_sync_hello(SyncHello {
                cursor: relay_domain::EventSeq(0),
                whole_author_parked: None,
            })
            .await
            .unwrap();
        tokio::time::timeout(Duration::from_secs(1), write_failed)
            .await
            .unwrap()
            .unwrap();

        // Traffic arriving at 800 ms must NOT reset the 1 s SHUTDOWN_TIMEOUT.
        tokio::time::advance(Duration::from_millis(800)).await;
        handle.push(Ok(event_text(1)));
        match receiver.recv().await {
            Ok(ServerFrame::Event(ev)) => assert_eq!(ev.event_seq.0, 1),
            other => panic!("expected event 1, got {other:?}"),
        }

        // Advancing past the remaining 200 ms finishes with the original Transport error.
        let started = Instant::now();
        assert_eq!(receiver.recv().await, Err(WsError::Transport));
        assert!(started.elapsed() <= SHUTDOWN_TIMEOUT);
        receiver.close().await;
    }

    /// Regression: cancellation during post-write-failure drain must end at once and drop
    /// the socket without awaiting `sink.close()` even if `poll_close` never finishes.
    #[tokio::test(start_paused = true)]
    async fn cancellation_during_post_write_drain_ends_at_once() {
        let (sender, receiver, handle, mut dropped, write_failed, _, _) = spawn_mock_connection(
            VecDeque::new(),
            false,
            false,
            WsTimings {
                heartbeat_interval: Duration::from_secs(60),
                dead_after: Duration::from_secs(120),
            },
        );
        handle.fail_flush_now();
        handle.stall_close();

        sender
            .send_sync_hello(SyncHello {
                cursor: relay_domain::EventSeq(0),
                whole_author_parked: None,
            })
            .await
            .unwrap();
        tokio::time::timeout(Duration::from_secs(1), write_failed)
            .await
            .unwrap()
            .unwrap();

        let started = Instant::now();
        receiver.close().await;
        assert_eq!(
            started.elapsed(),
            Duration::ZERO,
            "cancel during post-write drain must end without time passing"
        );
        assert!(
            dropped.try_recv().is_ok(),
            "socket must be dropped immediately on cancel after write failure"
        );
        assert!(
            !handle.close_called(),
            "sink.close() must not be awaited after write failure"
        );
    }

    /// Guard: cancellation of a healthy connection keeps its bounded `sink.close()`.
    #[tokio::test(start_paused = true)]
    async fn cancellation_of_healthy_connection_keeps_bounded_close() {
        let (_sender, receiver, handle, mut dropped, _, _, _) = spawn_mock_connection(
            VecDeque::new(),
            false,
            false,
            WsTimings {
                heartbeat_interval: Duration::from_secs(60),
                dead_after: Duration::from_secs(120),
            },
        );
        handle.stall_close();

        let started = Instant::now();
        receiver.close().await;
        assert!(
            handle.close_called(),
            "healthy connection cancel must still attempt sink.close()"
        );
        assert_eq!(
            started.elapsed(),
            SHUTDOWN_TIMEOUT,
            "healthy connection close must stay bounded by SHUTDOWN_TIMEOUT"
        );
        assert!(
            dropped.try_recv().is_ok(),
            "socket must be dropped once bounded close times out"
        );
    }

    /// Guard (Part D): queued terminal error is delivered once, then ConnectionClosed.
    #[tokio::test(start_paused = true)]
    async fn terminal_error_is_delivered_once_then_connection_closed() {
        let mut steps = VecDeque::new();
        steps.push_back(MockStep::Ready(Ok(close_msg(4012))));
        let (_sender, mut receiver, _handle, _dropped, _, _, _) = spawn_mock_connection(
            steps,
            false,
            false,
            WsTimings {
                heartbeat_interval: Duration::from_secs(60),
                dead_after: Duration::from_secs(120),
            },
        );

        assert_eq!(receiver.recv().await, Err(WsError::Replaced));
        assert_eq!(receiver.recv().await, Err(WsError::ConnectionClosed));
        receiver.close().await;
    }

    /// Guard (Part D): a close without a code maps to `WsError::ConnectionClosed`.
    #[tokio::test(start_paused = true)]
    async fn close_without_code_gives_connection_closed() {
        let mut steps = VecDeque::new();
        steps.push_back(MockStep::Ready(Ok(Message::Close(None))));
        let (_sender, mut receiver, _handle, _dropped, _, _, _) = spawn_mock_connection(
            steps,
            false,
            false,
            WsTimings {
                heartbeat_interval: Duration::from_secs(60),
                dead_after: Duration::from_secs(120),
            },
        );

        assert_eq!(receiver.recv().await, Err(WsError::ConnectionClosed));
        receiver.close().await;
    }

    async fn wait_for_read_count(reads: &mut mpsc::UnboundedReceiver<usize>, target: usize) {
        tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                match reads.recv().await {
                    Some(count) if count >= target => return,
                    Some(_) => {}
                    None => panic!("read notifications ended before reaching {target}"),
                }
            }
        })
        .await
        .unwrap_or_else(|_| panic!("timed out waiting for read count {target}"));
    }

    /// Regression (optional review point): cancellation ends the wait for space in
    /// a full inbound queue after the post-write read finishes.
    #[tokio::test(start_paused = true)]
    async fn cancellation_ends_full_inbound_wait_after_post_write_read() {
        let mut steps = VecDeque::new();
        for seq in 1..=OUTBOUND_BUFFER_FRAMES as u64 {
            steps.push_back(MockStep::Ready(Ok(event_text(seq))));
        }

        let (sender, receiver, handle, mut dropped, write_failed, _, mut reads) =
            spawn_mock_connection(
                steps,
                false,
                false,
                WsTimings {
                    heartbeat_interval: Duration::from_secs(60),
                    dead_after: Duration::from_secs(120),
                },
            );
        handle.fail_flush_now();

        // Fill the inbound queue completely so sending a terminal error blocks.
        wait_for_read_count(&mut reads, OUTBOUND_BUFFER_FRAMES).await;
        tokio::task::yield_now().await;

        // Trigger write failure, entering the post-write read drain.
        sender
            .send_sync_hello(SyncHello {
                cursor: relay_domain::EventSeq(0),
                whole_author_parked: None,
            })
            .await
            .unwrap();
        tokio::time::timeout(Duration::from_secs(1), write_failed)
            .await
            .unwrap()
            .unwrap();

        // Finish the post-write read with 4012 so run_connection blocks in
        // send_terminal_error waiting for space in the full inbound queue.
        handle.push(Ok(close_msg(4012)));
        wait_for_read_count(&mut reads, OUTBOUND_BUFFER_FRAMES + 1).await;
        tokio::task::yield_now().await;

        let started = Instant::now();
        receiver.close().await;
        assert_eq!(
            started.elapsed(),
            Duration::ZERO,
            "cancellation must end full-inbound terminal wait immediately"
        );
        assert!(
            dropped.try_recv().is_ok(),
            "socket must drop immediately when cancelled during full-inbound wait"
        );
    }
}
