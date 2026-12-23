//! WebSocket frame dispatch and wake-driven event streaming (`ADR-015`, `ADR-017`, `PRO-007`..`PRO-038`).

use std::{future::Future, io, sync::Arc, time::Duration};

use relay_domain::{DeviceId, EventSeq, UserId};
use relay_protocol::{
    CloseCode, Envelope, ErrorCode, ErrorFrame, Event, EventType as WireEventType, FrameType,
    MessageAccepted, MessageSend, PROTOCOL_VERSION, SyncAck, SyncCaughtUp, SyncHello,
    SyncResetRequired,
    limits::{MAX_FRAME_BYTES, SYNC_PAGE_SIZE},
};
use serde::{Deserialize, Serialize};
use sqlx::types::Uuid;
use time::{UtcOffset, format_description::well_known::Rfc3339};
use tokio::sync::watch;

use crate::{
    infrastructure::outbox::WakeBus,
    modules::{
        messaging::{
            ContentType, MessageBody, MessagingError, MessagingPorts, MessagingService,
            SendCommand, SendOutcome,
        },
        sync::{EventPage, EventType as SyncEventType, SyncError, SyncRepository, SyncService},
        uow::UnitOfWork,
    },
};

use super::{
    ConnectionHandle, ConnectionIdentity, WsFrame,
    connection::InboundHandler,
    rate_limit::{SendLimiter, retry_after_ms},
};

/// Facade over `MessagingService` so WS dispatch and tests remain decoupled from concrete ports.
pub trait MessageSender: Send + Sync + 'static {
    fn send(
        &self,
        caller: UserId,
        caller_device: DeviceId,
        cmd: SendCommand,
    ) -> impl Future<Output = Result<SendOutcome, MessagingError>> + Send;
}

impl<P: MessagingPorts + 'static> MessageSender for MessagingService<P> {
    fn send(
        &self,
        caller: UserId,
        caller_device: DeviceId,
        cmd: SendCommand,
    ) -> impl Future<Output = Result<SendOutcome, MessagingError>> + Send {
        MessagingService::send(self, caller, caller_device, cmd)
    }
}

/// Facade over `SyncService` for per-user cursor paging (`BE-014`, `BE-015`).
pub trait EventSyncer: Send + Sync + 'static {
    fn page(
        &self,
        user: UserId,
        after: EventSeq,
        limit: usize,
    ) -> impl Future<Output = Result<EventPage, SyncError>> + Send;
}

impl<U, R> EventSyncer for SyncService<U, R>
where
    U: UnitOfWork + 'static,
    R: SyncRepository<U::Tx> + 'static,
{
    fn page(
        &self,
        user: UserId,
        after: EventSeq,
        limit: usize,
    ) -> impl Future<Output = Result<EventPage, SyncError>> + Send {
        SyncService::page(self, user, after, limit)
    }
}

/// Per-connection inbound frame dispatcher and wake-driven live event pusher.
pub struct WsHandler<M, S, W> {
    identity: ConnectionIdentity,
    messaging: Arc<M>,
    sync: Arc<S>,
    wake_bus: Arc<W>,
    send_limiter: SendLimiter,
    handle: ConnectionHandle,
    wake_rx: Option<watch::Receiver<Option<EventSeq>>>,
    last_sent: Option<EventSeq>,
    /// Head of a wake already taken from `wake_rx` whose catch-up has not finished.
    pending_wake: Option<EventSeq>,
    closing: bool,
}

impl<M, S, W> WsHandler<M, S, W>
where
    M: MessageSender,
    S: EventSyncer,
    W: WakeBus + 'static,
{
    /// Creates a new handler bound to an authenticated connection and its bounded outbound handle.
    ///
    /// `send_limiter` must be the process-wide limiter so one user's devices share a bucket (`SEC-020`).
    pub fn new(
        identity: ConnectionIdentity,
        messaging: Arc<M>,
        sync: Arc<S>,
        wake_bus: Arc<W>,
        send_limiter: SendLimiter,
        handle: ConnectionHandle,
    ) -> Self {
        Self {
            identity,
            messaging,
            sync,
            wake_bus,
            send_limiter,
            handle,
            wake_rx: None,
            last_sent: None,
            pending_wake: None,
            closing: false,
        }
    }

    async fn handle_message_send(
        &self,
        request_id: Option<Uuid>,
        payload: serde_json::Value,
    ) -> io::Result<Option<WsFrame>> {
        let Ok(req) = serde_json::from_value::<MessageSend>(payload) else {
            return Ok(Some(error_frame(
                request_id,
                ErrorCode::InvalidFrame,
                "invalid message.send payload",
            )?));
        };
        if req.body.is_empty() {
            return Ok(Some(error_frame(
                request_id,
                ErrorCode::InvalidFrame,
                "message body must not be empty",
            )?));
        }
        let Ok(content_type) = ContentType::parse(&req.content_type) else {
            return Ok(Some(error_frame(
                request_id,
                ErrorCode::InvalidFrame,
                "invalid content type",
            )?));
        };
        let Ok(body) = MessageBody::new(req.body) else {
            return Ok(Some(error_frame(
                request_id,
                ErrorCode::InvalidFrame,
                "message body exceeds maximum size",
            )?));
        };

        let cmd = SendCommand {
            conversation_id: req.conversation_id,
            client_message_id: req.client_message_id,
            content_type,
            body,
        };

        match self
            .messaging
            .send(self.identity.user_id, self.identity.device_id, cmd)
            .await
        {
            Ok(outcome) => {
                let Ok(created_at) = outcome
                    .created_at
                    .to_offset(UtcOffset::UTC)
                    .format(&Rfc3339)
                else {
                    tracing::error!(
                        user_id = %self.identity.user_id,
                        message_id = %outcome.message_id,
                        "failed to format message created_at timestamp"
                    );
                    return Ok(Some(error_frame(
                        request_id,
                        ErrorCode::Internal,
                        "internal error",
                    )?));
                };
                Ok(Some(encode_envelope(
                    FrameType::MessageAccepted,
                    request_id,
                    MessageAccepted {
                        message_id: outcome.message_id,
                        conversation_id: outcome.conversation_id,
                        sequence_number: outcome.sequence_number,
                        created_at,
                    },
                )?))
            }
            Err(err) => {
                let (code, message) = match err {
                    MessagingError::NotFound => {
                        (ErrorCode::Forbidden, "not a member of conversation")
                    }
                    MessagingError::IdempotencyConflict => {
                        (ErrorCode::IdempotencyConflict, "idempotency conflict")
                    }
                    MessagingError::InvalidRequest
                    | MessagingError::InvalidContentType
                    | MessagingError::BodyTooLarge => (ErrorCode::InvalidFrame, "invalid message"),
                    MessagingError::Storage(_) => {
                        tracing::error!(
                            user_id = %self.identity.user_id,
                            device_id = %self.identity.device_id,
                            "message send storage failed"
                        );
                        (ErrorCode::Internal, "internal error")
                    }
                };
                Ok(Some(error_frame(request_id, code, message)?))
            }
        }
    }

    async fn handle_sync_hello(
        &mut self,
        request_id: Option<Uuid>,
        payload: serde_json::Value,
    ) -> io::Result<Option<WsFrame>> {
        let Ok(hello) = serde_json::from_value::<SyncHello>(payload) else {
            return Ok(Some(error_frame(
                request_id,
                ErrorCode::InvalidFrame,
                "invalid sync.hello payload",
            )?));
        };

        // This hello replaces the stream an interrupted wake belonged to and pages the log itself;
        // wakes published from here on stay unseen in `wake_rx`.
        self.pending_wake = None;

        // Subscribe before paging so any wake published during catch-up is observed afterwards.
        if self.wake_rx.is_none() {
            match self.wake_bus.subscribe(self.identity.user_id).await {
                Ok(rx) => self.wake_rx = Some(rx),
                Err(_) => {
                    tracing::error!(
                        user_id = %self.identity.user_id,
                        device_id = %self.identity.device_id,
                        "wake bus subscribe failed"
                    );
                    return Ok(Some(error_frame(
                        request_id,
                        ErrorCode::Unavailable,
                        "wake service unavailable",
                    )?));
                }
            }
        }

        self.stream_pages(hello.cursor, request_id, true).await
    }

    async fn stream_pages(
        &mut self,
        mut cursor: EventSeq,
        request_id: Option<Uuid>,
        emit_caught_up: bool,
    ) -> io::Result<Option<WsFrame>> {
        loop {
            let page = match self
                .sync
                .page(self.identity.user_id, cursor, SYNC_PAGE_SIZE)
                .await
            {
                Ok(page) => page,
                Err(SyncError::ResetRequired { head }) => {
                    self.last_sent = None;
                    self.wake_rx = None;
                    self.pending_wake = None;
                    return Ok(Some(encode_envelope(
                        FrameType::SyncResetRequired,
                        request_id,
                        SyncResetRequired { head: Some(head) },
                    )?));
                }
                Err(SyncError::UnknownEventType | SyncError::Storage(_)) => {
                    tracing::error!(
                        user_id = %self.identity.user_id,
                        device_id = %self.identity.device_id,
                        "sync page failed"
                    );
                    if self.last_sent.is_none() {
                        self.wake_rx = None;
                    }
                    return Ok(Some(error_frame(
                        request_id,
                        ErrorCode::Internal,
                        "internal error",
                    )?));
                }
            };

            let prev_cursor = cursor;
            for ev in page.events {
                let Some(conversation_id) = ev.conversation_id else {
                    tracing::error!(
                        user_id = %self.identity.user_id,
                        event_seq = ev.event_seq.0,
                        "user_events row missing required conversation_id"
                    );
                    return Ok(Some(error_frame(
                        request_id,
                        ErrorCode::Internal,
                        "internal error",
                    )?));
                };
                let wire_event = Event {
                    event_seq: ev.event_seq,
                    event_type: match ev.event_type {
                        SyncEventType::MessageNew => WireEventType::MessageNew,
                        SyncEventType::MessageDelivered => WireEventType::MessageDelivered,
                        SyncEventType::MessageRead => WireEventType::MessageRead,
                        SyncEventType::ConversationCreated => WireEventType::ConversationCreated,
                    },
                    conversation_id,
                    message_id: ev.message_id,
                    sequence_number: ev.sequence_number,
                    actor_id: ev.actor_id,
                };
                let frame = encode_envelope(FrameType::Event, None, wire_event)?;
                if !self.send_outbound(frame) {
                    return Ok(None);
                }
                // No `.await` between queueing the event and this update: a dropped future can
                // neither repeat nor skip an event.
                cursor = ev.event_seq;
                self.last_sent = Some(ev.event_seq);
            }

            if page.caught_up {
                self.last_sent = Some(self.last_sent.map_or(page.head, |sent| sent.max(page.head)));
                if emit_caught_up {
                    return Ok(Some(encode_envelope(
                        FrameType::SyncCaughtUp,
                        request_id,
                        SyncCaughtUp { head: page.head },
                    )?));
                }
                return Ok(None);
            }

            if cursor == prev_cursor {
                tracing::error!(
                    user_id = %self.identity.user_id,
                    cursor = cursor.0,
                    head = page.head.0,
                    "sync page returned empty non-caught-up batch"
                );
                return Ok(Some(error_frame(
                    request_id,
                    ErrorCode::Internal,
                    "internal error",
                )?));
            }

            // Let `write_frames` drain the bounded outbound queue between catch-up pages.
            tokio::task::yield_now().await;
        }
    }

    fn handle_sync_ack(
        &self,
        request_id: Option<Uuid>,
        payload: serde_json::Value,
    ) -> io::Result<Option<WsFrame>> {
        if serde_json::from_value::<SyncAck>(payload).is_err() {
            return Ok(Some(error_frame(
                request_id,
                ErrorCode::InvalidFrame,
                "invalid sync.ack payload",
            )?));
        }
        // TODO(ADR-016): persist device acked_event_seq when Increment 4 receipts land.
        Ok(None)
    }

    fn send_outbound(&self, frame: WsFrame) -> bool {
        self.handle.try_send(frame).is_ok()
    }
}

impl<M, S, W> InboundHandler for WsHandler<M, S, W>
where
    M: MessageSender,
    S: EventSyncer,
    W: WakeBus + 'static,
{
    async fn handle(&mut self, text: String) -> io::Result<Option<WsFrame>> {
        if self.closing {
            return Ok(None);
        }
        if text.len() > MAX_FRAME_BYTES {
            return Ok(Some(error_frame(
                None,
                ErrorCode::InvalidFrame,
                "frame exceeds maximum size",
            )?));
        }

        let envelope = match serde_json::from_str::<Envelope<serde_json::Value>>(&text) {
            Ok(envelope) => envelope,
            Err(_) => {
                let request_id = peek_request_id(&text);
                return Ok(Some(error_frame(
                    request_id,
                    ErrorCode::InvalidFrame,
                    "malformed frame",
                )?));
            }
        };

        if !relay_protocol::is_supported_version(envelope.version) {
            let err = error_frame(
                envelope.request_id,
                ErrorCode::UnsupportedVersion,
                "unsupported protocol version",
            )?;
            if self.send_outbound(err) {
                let _ =
                    self.send_outbound(WsFrame::Close(Some(CloseCode::ProtocolViolation.as_u16())));
            }
            self.closing = true;
            return Ok(None);
        }

        // `PRO-007`: client request envelopes carry `request_id` and a JSON object payload.
        if is_client_request(envelope.frame_type)
            && (envelope.request_id.is_none() || !envelope.payload.is_object())
        {
            return Ok(Some(error_frame(
                envelope.request_id,
                ErrorCode::InvalidFrame,
                "invalid client envelope",
            )?));
        }

        match envelope.frame_type {
            FrameType::MessageSend => {
                // SEC-020: every send attempt takes a token from the user's shared bucket.
                if let Err(wait) = self.send_limiter.check(self.identity.user_id) {
                    tracing::debug!(
                        user_id = %self.identity.user_id,
                        device_id = %self.identity.device_id,
                        "message send rate limited"
                    );
                    return Ok(Some(rate_limited_frame(envelope.request_id, wait)?));
                }
                self.handle_message_send(envelope.request_id, envelope.payload)
                    .await
            }
            FrameType::SyncHello => {
                self.handle_sync_hello(envelope.request_id, envelope.payload)
                    .await
            }
            FrameType::SyncAck => self.handle_sync_ack(envelope.request_id, envelope.payload),
            FrameType::MessageAccepted
            | FrameType::SyncCaughtUp
            | FrameType::SyncResetRequired
            | FrameType::Event
            | FrameType::Error => Ok(Some(error_frame(
                envelope.request_id,
                ErrorCode::InvalidFrame,
                "invalid client frame type",
            )?)),
            _ => Ok(None),
        }
    }

    /// Cancellation safe (`BE-026`): an inbound frame drops this future while a page is awaited, so
    /// the head stays in `pending_wake` and the next call resumes from `last_sent`. Wakes published
    /// meanwhile stay unseen in `wake_rx` for a later call.
    async fn next_wake(&mut self) -> io::Result<()> {
        let Some(rx) = self.wake_rx.as_mut() else {
            return std::future::pending().await;
        };
        if self.pending_wake.is_none() {
            if rx.changed().await.is_err() {
                self.wake_rx = None;
                return Ok(());
            }
            self.pending_wake = *rx.borrow_and_update();
        }
        if let (Some(wake_head), Some(last_sent)) = (self.pending_wake, self.last_sent)
            && wake_head > last_sent
            && let Some(frame) = self.stream_pages(last_sent, None, false).await?
        {
            let _ = self.send_outbound(frame);
        }
        // Also after a paging error, so a failing query cannot spin: clients reconnect on the
        // retryable `internal` frame, any later wake pages from `last_sent` again, and the rest is
        // left to the safety poll that `BE-027` still requires.
        self.pending_wake = None;
        Ok(())
    }
}

/// Client→server frame types whose envelopes `PRO-007` validates before dispatch.
fn is_client_request(frame_type: FrameType) -> bool {
    matches!(
        frame_type,
        FrameType::MessageSend | FrameType::SyncHello | FrameType::SyncAck | FrameType::AuthRefresh
    )
}

#[derive(Deserialize)]
struct RequestIdPeek {
    #[serde(default)]
    request_id: Option<Uuid>,
}

pub(super) fn peek_request_id(text: &str) -> Option<Uuid> {
    serde_json::from_str::<RequestIdPeek>(text)
        .ok()
        .and_then(|peek| peek.request_id)
}

fn encode_envelope<P: Serialize>(
    frame_type: FrameType,
    request_id: Option<Uuid>,
    payload: P,
) -> io::Result<WsFrame> {
    let envelope = Envelope {
        version: PROTOCOL_VERSION,
        frame_type,
        request_id,
        payload,
    };
    let encoded = serde_json::to_string(&envelope).map_err(io::Error::other)?;
    Ok(WsFrame::Text(encoded))
}

/// Encodes a catalog error frame, echoing `request_id` when the client sent one (`PRO-008`).
pub(super) fn error_frame(
    request_id: Option<Uuid>,
    code: ErrorCode,
    message: &'static str,
) -> io::Result<WsFrame> {
    encode_envelope(FrameType::Error, request_id, ErrorFrame::new(code, message))
}

/// Encodes a `rate_limited` error frame with its required `retry_after_ms` (`PRO-025`, `BE-046`).
pub(super) fn rate_limited_frame(request_id: Option<Uuid>, wait: Duration) -> io::Result<WsFrame> {
    encode_envelope(
        FrameType::Error,
        request_id,
        ErrorFrame::rate_limited("rate limit exceeded", retry_after_ms(wait)),
    )
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use crate::{
        infrastructure::outbox::{InProcessWakeBus, OutboxError},
        modules::{sync::UserEvent, uow::StorageError},
        transport::ws::{ConnectionRegistry, FrameSink, FrameSource, connection::spawn_with},
    };
    use relay_domain::{ClientMessageId, ConversationId, MessageId, SequenceNumber, SessionId};
    use serde_json::{Value, json};
    use std::{collections::HashMap, sync::Mutex, time::Duration};
    use time::OffsetDateTime;
    use tokio::{
        sync::{Semaphore, mpsc},
        task::JoinSet,
    };
    use tokio_util::sync::CancellationToken;

    #[derive(Default)]
    struct FakeMessagingState {
        outcomes: HashMap<ClientMessageId, (String, SendOutcome)>,
        next_error: Option<MessagingError>,
        calls: usize,
    }

    #[derive(Default)]
    struct FakeMessaging {
        state: Mutex<FakeMessagingState>,
    }

    impl FakeMessaging {
        fn set_error(&self, err: MessagingError) {
            self.state.lock().unwrap().next_error = Some(err);
        }
    }

    impl MessageSender for FakeMessaging {
        async fn send(
            &self,
            _caller: UserId,
            _caller_device: DeviceId,
            cmd: SendCommand,
        ) -> Result<SendOutcome, MessagingError> {
            let mut state = self.state.lock().unwrap();
            state.calls += 1;
            if let Some(err) = state.next_error.take() {
                return Err(err);
            }
            if let Some((body, outcome)) = state.outcomes.get(&cmd.client_message_id) {
                if body != cmd.body.as_str() {
                    return Err(MessagingError::IdempotencyConflict);
                }
                return Ok(SendOutcome {
                    duplicate: true,
                    ..*outcome
                });
            }
            let seq = u64::try_from(state.outcomes.len() + 1).unwrap();
            let outcome = SendOutcome {
                message_id: MessageId(Uuid::from_u128(0x1000 + u128::from(seq))),
                conversation_id: cmd.conversation_id,
                sequence_number: SequenceNumber(seq),
                created_at: OffsetDateTime::UNIX_EPOCH,
                duplicate: false,
            };
            state.outcomes.insert(
                cmd.client_message_id,
                (cmd.body.as_str().to_owned(), outcome),
            );
            Ok(outcome)
        }
    }

    #[derive(Default)]
    struct FakeSyncState {
        events: Vec<UserEvent>,
        head: u64,
        page_size: usize,
        reset_if_after_above_or_lag: Option<u64>,
        next_error: Option<SyncError>,
        page_calls: usize,
        fail_pages: bool,
        gate: Option<(mpsc::Sender<EventSeq>, Arc<Semaphore>)>,
    }

    #[derive(Default)]
    struct FakeSync {
        state: Mutex<FakeSyncState>,
    }

    /// Holds every page after its result is decided, like a query waiting for its commit.
    struct PageGate {
        entered: mpsc::Receiver<EventSeq>,
        permits: Arc<Semaphore>,
    }

    impl PageGate {
        /// Waits until a page is blocked and returns the cursor it was asked for.
        async fn entered(&mut self) -> EventSeq {
            tokio::time::timeout(Duration::from_secs(2), self.entered.recv())
                .await
                .expect("a page query must start")
                .unwrap()
        }

        fn release_one(&self) {
            self.permits.add_permits(1);
        }
    }

    impl FakeSync {
        fn push_event(&self, event: UserEvent) {
            let mut state = self.state.lock().unwrap();
            state.head = state.head.max(event.event_seq.0);
            state.events.push(event);
        }

        fn page_calls(&self) -> usize {
            self.state.lock().unwrap().page_calls
        }

        fn gate_pages(&self) -> PageGate {
            let (entered_tx, entered) = mpsc::channel(16);
            let permits = Arc::new(Semaphore::new(0));
            self.state.lock().unwrap().gate = Some((entered_tx, Arc::clone(&permits)));
            PageGate { entered, permits }
        }

        /// Later pages no longer block; the page blocked now continues.
        fn open_gate(&self, gate: &PageGate) {
            self.state.lock().unwrap().gate = None;
            gate.release_one();
        }

        fn read_page(&self, after: EventSeq, limit: usize) -> Result<EventPage, SyncError> {
            let mut state = self.state.lock().unwrap();
            state.page_calls += 1;
            if state.fail_pages {
                return Err(SyncError::Storage(StorageError));
            }
            if let Some(err) = state.next_error.take() {
                return Err(err);
            }
            let head = EventSeq(state.head);
            if after > head {
                return Err(SyncError::ResetRequired { head });
            }
            if let Some(threshold) = state.reset_if_after_above_or_lag
                && head.0.saturating_sub(after.0) > threshold
            {
                return Err(SyncError::ResetRequired { head });
            }
            let max = if state.page_size > 0 {
                limit.min(state.page_size)
            } else {
                limit
            };
            let mut filtered: Vec<UserEvent> = state
                .events
                .iter()
                .filter(|ev| ev.event_seq > after)
                .cloned()
                .collect();
            filtered.sort_by_key(|ev| ev.event_seq);
            filtered.truncate(max);
            let caught_up = filtered
                .last()
                .map_or(after >= head, |last| last.event_seq == head);
            Ok(EventPage {
                events: filtered,
                head,
                caught_up,
            })
        }
    }

    impl EventSyncer for FakeSync {
        async fn page(
            &self,
            _user: UserId,
            after: EventSeq,
            limit: usize,
        ) -> Result<EventPage, SyncError> {
            let page = self.read_page(after, limit);
            let gate = self.state.lock().unwrap().gate.clone();
            if let Some((entered, permits)) = gate {
                entered.try_send(after).unwrap();
                permits.acquire().await.unwrap().forget();
            }
            page
        }
    }

    struct FailingWakeBus;

    impl WakeBus for FailingWakeBus {
        async fn publish(
            &self,
            _user_id: UserId,
            _event_head: EventSeq,
        ) -> Result<(), OutboxError> {
            Ok(())
        }

        async fn subscribe(
            &self,
            _user_id: UserId,
        ) -> Result<watch::Receiver<Option<EventSeq>>, OutboxError> {
            Err(OutboxError::InvalidRow)
        }
    }

    struct Source(mpsc::Receiver<io::Result<WsFrame>>);

    impl FrameSource for Source {
        async fn next(&mut self) -> io::Result<Option<WsFrame>> {
            self.0.recv().await.transpose()
        }
    }

    struct Sink {
        frames: mpsc::Sender<WsFrame>,
    }

    impl FrameSink for Sink {
        async fn send(&mut self, frame: WsFrame) -> io::Result<()> {
            self.frames.send(frame).await.map_err(io::Error::other)
        }

        async fn close(&mut self, code: CloseCode) -> io::Result<()> {
            self.frames
                .send(WsFrame::Close(Some(code.as_u16())))
                .await
                .map_err(io::Error::other)
        }
    }

    struct Harness {
        messaging: Arc<FakeMessaging>,
        sync: Arc<FakeSync>,
        wake_bus: Arc<InProcessWakeBus>,
        registry: ConnectionRegistry,
        tasks: JoinSet<io::Result<()>>,
        drain: CancellationToken,
        in_tx: mpsc::Sender<io::Result<WsFrame>>,
        out_rx: mpsc::Receiver<WsFrame>,
        identity: ConnectionIdentity,
    }

    impl Harness {
        fn start() -> Self {
            let identity = ConnectionIdentity {
                user_id: UserId(Uuid::from_u128(1)),
                device_id: DeviceId(Uuid::from_u128(2)),
                session_id: SessionId(Uuid::from_u128(3)),
                family: None,
            };
            let messaging = Arc::new(FakeMessaging::default());
            let sync = Arc::new(FakeSync::default());
            let wake_bus = Arc::new(InProcessWakeBus::default());
            let registry = ConnectionRegistry::default();
            let mut tasks = JoinSet::new();
            let drain = CancellationToken::new();
            let (in_tx, in_rx) = mpsc::channel(32);
            let (out_tx, out_rx) = mpsc::channel(512);
            let m = Arc::clone(&messaging);
            let s = Arc::clone(&sync);
            let w = Arc::clone(&wake_bus);
            spawn_with(
                &mut tasks,
                registry.clone(),
                identity,
                Source(in_rx),
                Sink { frames: out_tx },
                move |handle| WsHandler::new(identity, m, s, w, SendLimiter::default(), handle),
                drain.clone(),
            );
            Self {
                messaging,
                sync,
                wake_bus,
                registry,
                tasks,
                drain,
                in_tx,
                out_rx,
                identity,
            }
        }

        async fn send_json(&self, value: Value) {
            self.in_tx
                .send(Ok(WsFrame::Text(value.to_string())))
                .await
                .unwrap();
        }

        async fn recv_json(&mut self) -> Value {
            loop {
                match tokio::time::timeout(Duration::from_secs(2), self.out_rx.recv())
                    .await
                    .unwrap()
                    .unwrap()
                {
                    WsFrame::Text(text) => return serde_json::from_str(&text).unwrap(),
                    WsFrame::Ping(_) | WsFrame::Pong(_) => continue,
                    other => assert_eq!(other, WsFrame::Text(String::new())),
                }
            }
        }

        async fn recv_close(&mut self) -> Option<u16> {
            loop {
                match tokio::time::timeout(Duration::from_secs(2), self.out_rx.recv())
                    .await
                    .unwrap()
                    .unwrap()
                {
                    WsFrame::Close(code) => return code,
                    WsFrame::Ping(_) | WsFrame::Pong(_) | WsFrame::Text(_) => continue,
                }
            }
        }

        async fn shutdown(mut self) {
            self.drain.cancel();
            while let Some(res) = self.tasks.join_next().await {
                res.unwrap().unwrap();
            }
        }
    }

    #[test]
    fn rate_limited_frame_matches_protocol_golden_fixture() {
        let fixture: Value = serde_json::from_str(include_str!(
            "../../../../../docs/protocol/fixtures/ws/error_rate_limited.json"
        ))
        .unwrap();
        let request_id = Uuid::parse_str("019b0000-0000-7000-8000-000000000014").unwrap();
        let WsFrame::Text(text) =
            rate_limited_frame(Some(request_id), Duration::from_millis(1_500)).unwrap()
        else {
            unreachable!("error frames are text");
        };
        assert_eq!(serde_json::from_str::<Value>(&text).unwrap(), fixture);
    }

    #[test]
    fn receipt_event_frames_match_protocol_golden_fixtures() {
        let conv_id =
            ConversationId(Uuid::parse_str("019b0000-0000-7000-8000-000000000003").unwrap());
        let msg_id = MessageId(Uuid::parse_str("019b0000-0000-7000-8000-000000000004").unwrap());
        let actor_id = UserId(Uuid::parse_str("019b0000-0000-7000-8000-000000000010").unwrap());

        for (raw, wire_event) in [
            (
                include_str!(
                    "../../../../../docs/protocol/fixtures/ws/event_message_delivered.json"
                ),
                Event {
                    event_seq: EventSeq(1018),
                    event_type: WireEventType::MessageDelivered,
                    conversation_id: conv_id,
                    message_id: Some(msg_id),
                    sequence_number: Some(SequenceNumber(42)),
                    actor_id: Some(actor_id),
                },
            ),
            (
                include_str!("../../../../../docs/protocol/fixtures/ws/event_message_read.json"),
                Event {
                    event_seq: EventSeq(1019),
                    event_type: WireEventType::MessageRead,
                    conversation_id: conv_id,
                    message_id: None,
                    sequence_number: Some(SequenceNumber(42)),
                    actor_id: Some(actor_id),
                },
            ),
        ] {
            let fixture: Value = serde_json::from_str(raw).unwrap();
            let WsFrame::Text(text) =
                encode_envelope(FrameType::Event, None, wire_event.clone()).unwrap()
            else {
                unreachable!("event frames are text");
            };
            assert_eq!(serde_json::from_str::<Value>(&text).unwrap(), fixture);

            let parsed: Envelope<Event> = serde_json::from_str(raw).unwrap();
            assert_eq!(parsed.version, PROTOCOL_VERSION);
            assert_eq!(parsed.frame_type, FrameType::Event);
            assert_eq!(parsed.request_id, None);
            assert_eq!(parsed.payload, wire_event);
        }
    }

    fn msg_event(user_id: UserId, seq: u64, conv: u128, msg: u128, msg_seq: u64) -> UserEvent {
        UserEvent {
            user_id,
            event_seq: EventSeq(seq),
            event_type: SyncEventType::MessageNew,
            conversation_id: Some(ConversationId(Uuid::from_u128(conv))),
            message_id: Some(MessageId(Uuid::from_u128(msg))),
            sequence_number: Some(SequenceNumber(msg_seq)),
            actor_id: None,
            created_at: OffsetDateTime::UNIX_EPOCH,
        }
    }

    #[tokio::test]
    async fn protocol_roundtrip_ws_send_ack_protocol_limits_ws_invalid_payload_message_send_accepted_duplicate_and_errors()
     {
        let mut h = Harness::start();
        let req_id = Uuid::from_u128(0xAA);
        let client_msg_id = Uuid::from_u128(0xBB);
        let conv_id = Uuid::from_u128(0xCC);

        h.send_json(json!({
            "version": 1,
            "type": "message.send",
            "request_id": req_id,
            "payload": {
                "client_message_id": client_msg_id,
                "conversation_id": conv_id,
                "content_type": "text/plain",
                "body": "hello"
            }
        }))
        .await;
        let accepted = h.recv_json().await;
        assert_eq!(accepted["type"], "message.accepted");
        assert_eq!(accepted["request_id"], req_id.to_string());
        assert_eq!(accepted["payload"]["sequence_number"], 1);
        assert_eq!(accepted["payload"]["conversation_id"], conv_id.to_string());

        // Duplicate retry echoes the original acceptance.
        let req_id_2 = Uuid::from_u128(0xAB);
        h.send_json(json!({
            "version": 1,
            "type": "message.send",
            "request_id": req_id_2,
            "payload": {
                "client_message_id": client_msg_id,
                "conversation_id": conv_id,
                "content_type": "text/plain",
                "body": "hello"
            }
        }))
        .await;
        let retry = h.recv_json().await;
        assert_eq!(retry["type"], "message.accepted");
        assert_eq!(retry["request_id"], req_id_2.to_string());
        assert_eq!(
            retry["payload"]["message_id"],
            accepted["payload"]["message_id"]
        );

        // Conflicting retry maps to idempotency_conflict.
        let req_id_3 = Uuid::from_u128(0xAC);
        h.send_json(json!({
            "version": 1,
            "type": "message.send",
            "request_id": req_id_3,
            "payload": {
                "client_message_id": client_msg_id,
                "conversation_id": conv_id,
                "content_type": "text/plain",
                "body": "changed"
            }
        }))
        .await;
        let conflict = h.recv_json().await;
        assert_eq!(conflict["type"], "error");
        assert_eq!(conflict["request_id"], req_id_3.to_string());
        assert_eq!(conflict["payload"]["code"], "idempotency_conflict");
        assert_eq!(conflict["payload"]["retryable"], false);

        // Non-member -> forbidden; storage -> internal.
        for (err, expected_code, expected_retryable) in [
            (MessagingError::NotFound, "forbidden", false),
            (MessagingError::Storage(StorageError), "internal", true),
        ] {
            h.messaging.set_error(err);
            let req = Uuid::now_v7();
            h.send_json(json!({
                "version": 1,
                "type": "message.send",
                "request_id": req,
                "payload": {
                    "client_message_id": Uuid::now_v7(),
                    "conversation_id": conv_id,
                    "content_type": "text/plain",
                    "body": "hello"
                }
            }))
            .await;
            let resp = h.recv_json().await;
            assert_eq!(resp["type"], "error");
            assert_eq!(resp["request_id"], req.to_string());
            assert_eq!(resp["payload"]["code"], expected_code);
            assert_eq!(resp["payload"]["retryable"], expected_retryable);
        }

        // Empty body, oversize body, bad content type -> invalid_frame without calling service.
        let calls_before = h.messaging.state.lock().unwrap().calls;
        for (content_type, body) in [
            ("text/plain", String::new()),
            (
                "text/plain",
                "x".repeat(relay_protocol::limits::MAX_BODY_BYTES + 1),
            ),
            ("text/html", "hello".to_owned()),
        ] {
            let req = Uuid::now_v7();
            h.send_json(json!({
                "version": 1,
                "type": "message.send",
                "request_id": req,
                "payload": {
                    "client_message_id": Uuid::now_v7(),
                    "conversation_id": conv_id,
                    "content_type": content_type,
                    "body": body
                }
            }))
            .await;
            let resp = h.recv_json().await;
            assert_eq!(resp["type"], "error");
            assert_eq!(resp["request_id"], req.to_string());
            assert_eq!(resp["payload"]["code"], "invalid_frame");
            assert_eq!(resp["payload"]["retryable"], false);
            assert!(!resp.to_string().contains("xxx"));
        }
        assert_eq!(h.messaging.state.lock().unwrap().calls, calls_before);

        h.shutdown().await;
    }

    #[tokio::test]
    async fn message_send_envelope_validation_rejects_missing_request_id_without_dispatch() {
        let mut h = Harness::start();
        h.send_json(json!({
            "version": 1,
            "type": "message.send",
            "payload": {
                "client_message_id": Uuid::from_u128(0x11),
                "conversation_id": Uuid::from_u128(0x22),
                "content_type": "text/plain",
                "body": "hello"
            }
        }))
        .await;
        let err = h.recv_json().await;
        assert_eq!(err["type"], "error");
        assert!(err.get("request_id").is_none());
        assert_eq!(err["payload"]["code"], "invalid_frame");
        assert_eq!(err["payload"]["retryable"], false);
        // The rejected envelope never reached the messaging service or produced an acceptance.
        assert_eq!(h.messaging.state.lock().unwrap().calls, 0);
        assert!(h.out_rx.try_recv().is_err());

        h.shutdown().await;
    }

    #[tokio::test]
    async fn message_send_envelope_validation_rejects_non_object_payloads() {
        let mut h = Harness::start();
        for payload in [json!([1, 2, 3]), json!("text"), json!(7), Value::Null] {
            let req = Uuid::now_v7();
            h.send_json(json!({
                "version": 1,
                "type": "message.send",
                "request_id": req,
                "payload": payload
            }))
            .await;
            let err = h.recv_json().await;
            assert_eq!(err["type"], "error");
            assert_eq!(err["request_id"], req.to_string());
            assert_eq!(err["payload"]["code"], "invalid_frame");
            assert_eq!(err["payload"]["retryable"], false);
        }
        assert_eq!(h.messaging.state.lock().unwrap().calls, 0);

        h.shutdown().await;
    }

    #[tokio::test]
    async fn message_send_envelope_validation_accepts_a_valid_frame() {
        let mut h = Harness::start();
        let req_id = Uuid::from_u128(0x77);
        let conv_id = Uuid::from_u128(0x88);
        h.send_json(json!({
            "version": 1,
            "type": "message.send",
            "request_id": req_id,
            "payload": {
                "client_message_id": Uuid::from_u128(0x99),
                "conversation_id": conv_id,
                "content_type": "text/plain",
                "body": "hello"
            }
        }))
        .await;
        let accepted = h.recv_json().await;
        assert_eq!(accepted["type"], "message.accepted");
        assert_eq!(accepted["request_id"], req_id.to_string());
        assert_eq!(accepted["payload"]["conversation_id"], conv_id.to_string());

        h.shutdown().await;
    }

    #[tokio::test]
    async fn server_event_envelope_validation_omits_request_id() {
        let mut h = Harness::start();
        h.sync
            .push_event(msg_event(h.identity.user_id, 1, 10, 101, 1));
        h.send_json(json!({
            "version": 1,
            "type": "sync.hello",
            "request_id": Uuid::now_v7(),
            "payload": { "cursor": 0 }
        }))
        .await;
        let ev = h.recv_json().await;
        assert_eq!(ev["type"], "event");
        assert_eq!(ev["version"], 1);
        assert_eq!(ev["payload"]["event_seq"], 1);
        assert!(ev.get("request_id").is_none());

        h.shutdown().await;
    }

    #[tokio::test]
    async fn sync_hello_pages_all_events_including_conversation_created_and_caught_up() {
        let mut h = Harness::start();
        h.sync.state.lock().unwrap().page_size = 2;
        h.sync.push_event(UserEvent {
            user_id: h.identity.user_id,
            event_seq: EventSeq(1),
            event_type: SyncEventType::ConversationCreated,
            conversation_id: Some(ConversationId(Uuid::from_u128(10))),
            message_id: None,
            sequence_number: None,
            actor_id: None,
            created_at: OffsetDateTime::UNIX_EPOCH,
        });
        for seq in 2..=5 {
            h.sync.push_event(msg_event(
                h.identity.user_id,
                seq,
                10,
                100 + seq as u128,
                seq - 1,
            ));
        }

        let req_id = Uuid::from_u128(0xDD);
        h.send_json(json!({
            "version": 1,
            "type": "sync.hello",
            "request_id": req_id,
            "payload": { "cursor": 0 }
        }))
        .await;

        for expected_seq in 1..=5 {
            let ev = h.recv_json().await;
            assert_eq!(ev["type"], "event");
            assert!(ev.get("request_id").is_none());
            assert_eq!(ev["payload"]["event_seq"], expected_seq);
            if expected_seq == 1 {
                assert_eq!(ev["payload"]["event_type"], "conversation.created");
                assert!(ev["payload"].get("message_id").is_none());
                assert!(ev["payload"].get("sequence_number").is_none());
            } else {
                assert_eq!(ev["payload"]["event_type"], "message.new");
                assert_eq!(ev["payload"]["sequence_number"], expected_seq - 1);
            }
        }
        let caught_up = h.recv_json().await;
        assert_eq!(caught_up["type"], "sync.caught_up");
        assert_eq!(caught_up["request_id"], req_id.to_string());
        assert_eq!(caught_up["payload"]["head"], 5);

        // sync.ack is accepted without error.
        h.send_json(json!({
            "version": 1,
            "type": "sync.ack",
            "request_id": Uuid::now_v7(),
            "payload": { "cursor": 5 }
        }))
        .await;
        tokio::task::yield_now().await;
        assert!(h.out_rx.try_recv().is_err());

        h.shutdown().await;
    }

    #[tokio::test]
    async fn sync_hello_streams_more_than_outbound_buffer_across_pages() {
        let mut h = Harness::start();
        h.sync.state.lock().unwrap().page_size = 100;
        for seq in 1..=320 {
            h.sync.push_event(msg_event(
                h.identity.user_id,
                seq,
                10,
                1000 + seq as u128,
                seq,
            ));
        }
        let req_id = Uuid::now_v7();
        h.send_json(json!({
            "version": 1,
            "type": "sync.hello",
            "request_id": req_id,
            "payload": { "cursor": 0 }
        }))
        .await;
        for expected_seq in 1..=320 {
            let ev = h.recv_json().await;
            assert_eq!(ev["type"], "event");
            assert_eq!(ev["payload"]["event_seq"], expected_seq);
        }
        let caught_up = h.recv_json().await;
        assert_eq!(caught_up["type"], "sync.caught_up");
        assert_eq!(caught_up["payload"]["head"], 320);

        h.shutdown().await;
    }

    #[tokio::test]
    async fn sync_hello_reset_required_and_null_conversation_id_error() {
        let mut h = Harness::start();
        h.sync.state.lock().unwrap().reset_if_after_above_or_lag = Some(10);
        for seq in 1..=12 {
            h.sync.push_event(msg_event(
                h.identity.user_id,
                seq,
                10,
                100 + seq as u128,
                seq,
            ));
        }

        // Cursor ahead of head -> sync.reset_required.
        let req_ahead = Uuid::now_v7();
        h.send_json(json!({
            "version": 1,
            "type": "sync.hello",
            "request_id": req_ahead,
            "payload": { "cursor": 99 }
        }))
        .await;
        let reset = h.recv_json().await;
        assert_eq!(reset["type"], "sync.reset_required");
        assert_eq!(reset["request_id"], req_ahead.to_string());
        assert_eq!(reset["payload"]["head"], 12);

        // Cursor too far behind -> sync.reset_required.
        let req_old = Uuid::now_v7();
        h.send_json(json!({
            "version": 1,
            "type": "sync.hello",
            "request_id": req_old,
            "payload": { "cursor": 0 }
        }))
        .await;
        let reset_old = h.recv_json().await;
        assert_eq!(reset_old["type"], "sync.reset_required");
        assert_eq!(reset_old["request_id"], req_old.to_string());
        assert_eq!(reset_old["payload"]["head"], 12);

        // NULL conversation_id row -> error internal (do not skip!).
        h.sync.state.lock().unwrap().reset_if_after_above_or_lag = None;
        h.sync.push_event(UserEvent {
            user_id: h.identity.user_id,
            event_seq: EventSeq(13),
            event_type: SyncEventType::MessageNew,
            conversation_id: None,
            message_id: Some(MessageId(Uuid::from_u128(999))),
            sequence_number: Some(SequenceNumber(13)),
            actor_id: None,
            created_at: OffsetDateTime::UNIX_EPOCH,
        });
        let req_null = Uuid::now_v7();
        h.send_json(json!({
            "version": 1,
            "type": "sync.hello",
            "request_id": req_null,
            "payload": { "cursor": 11 }
        }))
        .await;
        let ev12 = h.recv_json().await;
        assert_eq!(ev12["payload"]["event_seq"], 12);
        let err = h.recv_json().await;
        assert_eq!(err["type"], "error");
        assert_eq!(err["request_id"], req_null.to_string());
        assert_eq!(err["payload"]["code"], "internal");
        assert_eq!(err["payload"]["retryable"], true);

        h.shutdown().await;
    }

    #[tokio::test]
    async fn wake_push_delivers_in_order_ignores_stale_and_unsubscribes_on_close() {
        let mut h = Harness::start();
        let req_id = Uuid::now_v7();
        h.send_json(json!({
            "version": 1,
            "type": "sync.hello",
            "request_id": req_id,
            "payload": { "cursor": 0 }
        }))
        .await;
        let caught_up = h.recv_json().await;
        assert_eq!(caught_up["type"], "sync.caught_up");
        assert_eq!(caught_up["payload"]["head"], 0);

        // Publish event 1 and 2, wake with head=2.
        h.sync
            .push_event(msg_event(h.identity.user_id, 1, 10, 101, 1));
        h.sync
            .push_event(msg_event(h.identity.user_id, 2, 10, 102, 2));
        h.wake_bus
            .publish(h.identity.user_id, EventSeq(2))
            .await
            .unwrap();

        let ev1 = h.recv_json().await;
        let ev2 = h.recv_json().await;
        assert_eq!(ev1["payload"]["event_seq"], 1);
        assert_eq!(ev2["payload"]["event_seq"], 2);
        assert!(ev1.get("request_id").is_none());

        // Stale wake (head <= last_sent) should not page or emit duplicates.
        let calls_before = h.sync.state.lock().unwrap().page_calls;
        h.wake_bus
            .publish(h.identity.user_id, EventSeq(2))
            .await
            .unwrap();
        tokio::task::yield_now().await;
        assert!(h.out_rx.try_recv().is_err());
        assert_eq!(h.sync.state.lock().unwrap().page_calls, calls_before);

        // Close connection and verify WakeBus subscription is dropped.
        drop(h.in_tx);
        while let Some(res) = h.tasks.join_next().await {
            res.unwrap().unwrap();
        }
        assert!(h.registry.is_empty());
        // A new publish cleans up / finds 0 subscribers (verified by subsequent subscribe seeing None).
        h.wake_bus
            .publish(h.identity.user_id, EventSeq(99))
            .await
            .unwrap();
        let fresh_rx = h.wake_bus.subscribe(h.identity.user_id).await.unwrap();
        assert_eq!(*fresh_rx.borrow(), None);
    }

    #[tokio::test]
    async fn protocol_version_negotiation_accepts_current_and_rejects_future() {
        let mut h = Harness::start();
        h.send_json(json!({
            "version": PROTOCOL_VERSION,
            "type": "sync.hello",
            "request_id": Uuid::now_v7(),
            "payload": { "cursor": 0 }
        }))
        .await;
        assert_eq!(h.recv_json().await["type"], "sync.caught_up");
        let request = Uuid::now_v7();
        h.send_json(json!({
            "version": PROTOCOL_VERSION + 1,
            "type": "sync.hello",
            "request_id": request,
            "payload": { "cursor": 0 }
        }))
        .await;
        let error = h.recv_json().await;
        assert_eq!(error["type"], "error");
        assert_eq!(error["request_id"], request.to_string());
        assert_eq!(error["payload"]["code"], "unsupported_version");
        assert_eq!(h.recv_close().await, Some(4003));
        while let Some(result) = h.tasks.join_next().await {
            result.unwrap().unwrap();
        }
    }

    #[tokio::test]
    async fn ws_oversize_frame_ws_unsupported_version_malformed_unknown_and_unsupported_version_frames()
     {
        let mut h = Harness::start();

        // Unknown frame type is ignored.
        h.send_json(json!({
            "version": 1,
            "type": "future.unknown.frame",
            "request_id": Uuid::now_v7(),
            "payload": { "x": 1 }
        }))
        .await;

        // Malformed JSON without request_id -> invalid_frame, no request_id.
        h.in_tx
            .send(Ok(WsFrame::Text("{not json".into())))
            .await
            .unwrap();
        let err_no_id = h.recv_json().await;
        assert_eq!(err_no_id["type"], "error");
        assert!(err_no_id.get("request_id").is_none());
        assert_eq!(err_no_id["payload"]["code"], "invalid_frame");

        // Malformed frame with valid request_id -> echoes request_id.
        let bad_req_id = Uuid::from_u128(0xEE);
        h.send_json(json!({
            "version": 1,
            "type": "sync.ack",
            "request_id": bad_req_id,
            "payload": { "wrong": true }
        }))
        .await;
        let err_with_id = h.recv_json().await;
        assert_eq!(err_with_id["type"], "error");
        assert_eq!(err_with_id["request_id"], bad_req_id.to_string());
        assert_eq!(err_with_id["payload"]["code"], "invalid_frame");

        // Oversized frame (> 64 KiB) -> invalid_frame before JSON parsing.
        h.in_tx
            .send(Ok(WsFrame::Text("x".repeat(MAX_FRAME_BYTES + 1))))
            .await
            .unwrap();
        let err_big = h.recv_json().await;
        assert_eq!(err_big["type"], "error");
        assert_eq!(err_big["payload"]["code"], "invalid_frame");

        // Unsupported version -> unsupported_version error then close 4003.
        let ver_req = Uuid::from_u128(0xEF);
        h.send_json(json!({
            "version": 99,
            "type": "sync.hello",
            "request_id": ver_req,
            "payload": { "cursor": 0 }
        }))
        .await;
        let ver_err = h.recv_json().await;
        assert_eq!(ver_err["type"], "error");
        assert_eq!(ver_err["request_id"], ver_req.to_string());
        assert_eq!(ver_err["payload"]["code"], "unsupported_version");
        assert_eq!(h.recv_close().await, Some(4003));
        while let Some(res) = h.tasks.join_next().await {
            res.unwrap().unwrap();
        }
    }

    #[tokio::test]
    async fn wake_bus_subscribe_failure_returns_unavailable() {
        let identity = ConnectionIdentity {
            user_id: UserId(Uuid::from_u128(1)),
            device_id: DeviceId(Uuid::from_u128(2)),
            session_id: SessionId(Uuid::from_u128(3)),
            family: None,
        };
        let (in_tx, in_rx) = mpsc::channel(8);
        let (out_tx, mut out_rx) = mpsc::channel(16);
        let mut tasks = JoinSet::new();
        let drain = CancellationToken::new();
        spawn_with(
            &mut tasks,
            ConnectionRegistry::default(),
            identity,
            Source(in_rx),
            Sink { frames: out_tx },
            |handle| {
                WsHandler::new(
                    identity,
                    Arc::new(FakeMessaging::default()),
                    Arc::new(FakeSync::default()),
                    Arc::new(FailingWakeBus),
                    SendLimiter::default(),
                    handle,
                )
            },
            drain.clone(),
        );

        let req_id = Uuid::now_v7();
        in_tx
            .send(Ok(WsFrame::Text(
                json!({
                    "version": 1,
                    "type": "sync.hello",
                    "request_id": req_id,
                    "payload": { "cursor": 0 }
                })
                .to_string(),
            )))
            .await
            .unwrap();
        let frame = out_rx.recv().await.unwrap();
        assert!(
            matches!(frame, WsFrame::Text(_)),
            "expected error text frame: {frame:?}"
        );
        let WsFrame::Text(raw) = frame else {
            return;
        };
        let parsed: Value = serde_json::from_str(&raw).unwrap();
        assert_eq!(parsed["type"], "error");
        assert_eq!(parsed["request_id"], req_id.to_string());
        assert_eq!(parsed["payload"]["code"], "unavailable");
        assert_eq!(parsed["payload"]["retryable"], true);

        drain.cancel();
        while let Some(res) = tasks.join_next().await {
            res.unwrap().unwrap();
        }
    }

    #[tokio::test]
    async fn sync_reset_required_carries_decision_head() {
        use crate::modules::sync::NewUserEvent;

        #[derive(Default)]
        struct AdvancingState {
            heads: HashMap<UserId, u64>,
            advance_on_head_read: u64,
            head_reads: usize,
        }

        struct DummyTx;

        #[derive(Clone, Default)]
        struct DummyUow;

        impl UnitOfWork for DummyUow {
            type Tx = DummyTx;

            async fn begin(&self) -> Result<Self::Tx, StorageError> {
                Ok(DummyTx)
            }

            async fn commit(&self, _tx: Self::Tx) -> Result<(), StorageError> {
                Ok(())
            }
        }

        #[derive(Clone)]
        struct AdvancingRepo(Arc<Mutex<AdvancingState>>);

        impl SyncRepository<DummyTx> for AdvancingRepo {
            async fn next_event_seq(
                &self,
                _tx: &mut DummyTx,
                _user: UserId,
            ) -> Result<EventSeq, SyncError> {
                Err(SyncError::Storage(StorageError))
            }

            async fn insert_event(
                &self,
                _tx: &mut DummyTx,
                _user: UserId,
                _seq: EventSeq,
                _event: &NewUserEvent,
            ) -> Result<(), SyncError> {
                Err(SyncError::Storage(StorageError))
            }

            async fn page_events(
                &self,
                _tx: &mut DummyTx,
                _user: UserId,
                _after: EventSeq,
                _limit: usize,
            ) -> Result<Vec<UserEvent>, SyncError> {
                Ok(Vec::new())
            }

            async fn head(&self, _tx: &mut DummyTx, user: UserId) -> Result<EventSeq, SyncError> {
                let mut state = self.0.lock().unwrap();
                state.head_reads += 1;
                let decision_head = *state.heads.get(&user).unwrap_or(&0);
                let delta = state.advance_on_head_read;
                state.heads.insert(user, decision_head + delta);
                Ok(EventSeq(decision_head))
            }
        }

        let caller = UserId(Uuid::from_u128(1));
        let other_user = UserId(Uuid::from_u128(99));
        let state = Arc::new(Mutex::new(AdvancingState {
            heads: HashMap::from([(other_user, 9_999)]),
            advance_on_head_read: 5,
            head_reads: 0,
        }));
        let sync_service = Arc::new(SyncService::new(
            DummyUow,
            AdvancingRepo(Arc::clone(&state)),
        ));

        let identity = ConnectionIdentity {
            user_id: caller,
            device_id: DeviceId(Uuid::from_u128(2)),
            session_id: SessionId(Uuid::from_u128(3)),
            family: None,
        };
        let (in_tx, in_rx) = mpsc::channel(16);
        let (out_tx, mut out_rx) = mpsc::channel(32);
        let mut tasks = JoinSet::new();
        let drain = CancellationToken::new();
        let wake_bus = Arc::new(InProcessWakeBus::default());
        spawn_with(
            &mut tasks,
            ConnectionRegistry::default(),
            identity,
            Source(in_rx),
            Sink { frames: out_tx },
            |handle| {
                WsHandler::new(
                    identity,
                    Arc::new(FakeMessaging::default()),
                    Arc::clone(&sync_service),
                    Arc::clone(&wake_bus),
                    SendLimiter::default(),
                    handle,
                )
            },
            drain.clone(),
        );

        async fn recv_text_json(out_rx: &mut mpsc::Receiver<WsFrame>) -> Value {
            loop {
                match tokio::time::timeout(Duration::from_secs(2), out_rx.recv())
                    .await
                    .unwrap()
                    .unwrap()
                {
                    WsFrame::Text(text) => return serde_json::from_str::<Value>(&text).unwrap(),
                    WsFrame::Ping(_) | WsFrame::Pong(_) => continue,
                    other => {
                        assert_eq!(other, WsFrame::Text(String::new()));
                    }
                }
            }
        }

        // 1. Empty user log (head = 0) with ahead-of-head cursor (cursor = 1).
        // Even though storage advances to 5 immediately after the decision read, the frame carries 0.
        let req_zero = Uuid::now_v7();
        in_tx
            .send(Ok(WsFrame::Text(
                json!({
                    "version": 1,
                    "type": "sync.hello",
                    "request_id": req_zero,
                    "payload": { "cursor": 1 }
                })
                .to_string(),
            )))
            .await
            .unwrap();
        let zero_frame = recv_text_json(&mut out_rx).await;
        assert_eq!(zero_frame["type"], "sync.reset_required");
        assert_eq!(zero_frame["request_id"], req_zero.to_string());
        assert_eq!(zero_frame["payload"]["head"], 0);
        assert_eq!(state.lock().unwrap().head_reads, 1);

        // 2. Ahead-of-head cursor with non-zero committed head (12 -> concurrent advance to 17).
        state.lock().unwrap().heads.insert(caller, 12);
        let req_ahead = Uuid::now_v7();
        in_tx
            .send(Ok(WsFrame::Text(
                json!({
                    "version": 1,
                    "type": "sync.hello",
                    "request_id": req_ahead,
                    "payload": { "cursor": 99 }
                })
                .to_string(),
            )))
            .await
            .unwrap();
        let ahead_frame = recv_text_json(&mut out_rx).await;
        assert_eq!(ahead_frame["type"], "sync.reset_required");
        assert_eq!(ahead_frame["request_id"], req_ahead.to_string());
        assert_eq!(ahead_frame["payload"]["head"], 12);
        assert_eq!(state.lock().unwrap().head_reads, 2);

        // 3. Stale cursor beyond RESET_THRESHOLD (1050 - 10 = 1040 > 1000; concurrent advance to 1055).
        state.lock().unwrap().heads.insert(caller, 1_050);
        let req_stale = Uuid::now_v7();
        in_tx
            .send(Ok(WsFrame::Text(
                json!({
                    "version": 1,
                    "type": "sync.hello",
                    "request_id": req_stale,
                    "payload": { "cursor": 10 }
                })
                .to_string(),
            )))
            .await
            .unwrap();
        let stale_frame = recv_text_json(&mut out_rx).await;
        assert_eq!(stale_frame["type"], "sync.reset_required");
        assert_eq!(stale_frame["request_id"], req_stale.to_string());
        assert_eq!(stale_frame["payload"]["head"], 1_050);
        assert_eq!(state.lock().unwrap().head_reads, 3);

        drain.cancel();
        while let Some(res) = tasks.join_next().await {
            res.unwrap().unwrap();
        }
    }

    #[tokio::test]
    async fn sync_hello_streams_receipt_events_with_and_without_actor_id_and_rejects_unknown_event_type()
     {
        let mut h = Harness::start();
        let actor_id = UserId(Uuid::from_u128(0xABCD));
        let conv_id = ConversationId(Uuid::from_u128(10));
        let msg_id = MessageId(Uuid::from_u128(20));

        h.sync.push_event(UserEvent {
            user_id: h.identity.user_id,
            event_seq: EventSeq(1),
            event_type: SyncEventType::MessageDelivered,
            conversation_id: Some(conv_id),
            message_id: Some(msg_id),
            sequence_number: Some(SequenceNumber(42)),
            actor_id: Some(actor_id),
            created_at: OffsetDateTime::UNIX_EPOCH,
        });
        h.sync.push_event(UserEvent {
            user_id: h.identity.user_id,
            event_seq: EventSeq(2),
            event_type: SyncEventType::MessageDelivered,
            conversation_id: Some(conv_id),
            message_id: Some(msg_id),
            sequence_number: Some(SequenceNumber(43)),
            actor_id: None,
            created_at: OffsetDateTime::UNIX_EPOCH,
        });
        h.sync.push_event(UserEvent {
            user_id: h.identity.user_id,
            event_seq: EventSeq(3),
            event_type: SyncEventType::MessageRead,
            conversation_id: Some(conv_id),
            message_id: None,
            sequence_number: Some(SequenceNumber(42)),
            actor_id: Some(actor_id),
            created_at: OffsetDateTime::UNIX_EPOCH,
        });
        h.sync.push_event(UserEvent {
            user_id: h.identity.user_id,
            event_seq: EventSeq(4),
            event_type: SyncEventType::MessageRead,
            conversation_id: Some(conv_id),
            message_id: None,
            sequence_number: Some(SequenceNumber(43)),
            actor_id: None,
            created_at: OffsetDateTime::UNIX_EPOCH,
        });

        let req_id = Uuid::now_v7();
        h.send_json(json!({
            "version": 1,
            "type": "sync.hello",
            "request_id": req_id,
            "payload": { "cursor": 0 }
        }))
        .await;

        let ev1 = h.recv_json().await;
        assert_eq!(ev1["payload"]["event_type"], "message.delivered");
        assert_eq!(ev1["payload"]["message_id"], msg_id.0.to_string());
        assert_eq!(ev1["payload"]["sequence_number"], 42);
        assert_eq!(ev1["payload"]["actor_id"], actor_id.0.to_string());

        let ev2 = h.recv_json().await;
        assert_eq!(ev2["payload"]["event_type"], "message.delivered");
        assert_eq!(ev2["payload"]["sequence_number"], 43);
        assert!(ev2["payload"].get("actor_id").is_none());

        let ev3 = h.recv_json().await;
        assert_eq!(ev3["payload"]["event_type"], "message.read");
        assert!(ev3["payload"].get("message_id").is_none());
        assert_eq!(ev3["payload"]["sequence_number"], 42);
        assert_eq!(ev3["payload"]["actor_id"], actor_id.0.to_string());

        let ev4 = h.recv_json().await;
        assert_eq!(ev4["payload"]["event_type"], "message.read");
        assert!(ev4["payload"].get("message_id").is_none());
        assert_eq!(ev4["payload"]["sequence_number"], 43);
        assert!(ev4["payload"].get("actor_id").is_none());

        let caught_up = h.recv_json().await;
        assert_eq!(caught_up["type"], "sync.caught_up");
        assert_eq!(caught_up["payload"]["head"], 4);

        // Unknown event type from sync still surfaces retryable `internal` error.
        h.sync.state.lock().unwrap().next_error = Some(SyncError::UnknownEventType);
        let req_unknown = Uuid::now_v7();
        h.send_json(json!({
            "version": 1,
            "type": "sync.hello",
            "request_id": req_unknown,
            "payload": { "cursor": 4 }
        }))
        .await;
        let err = h.recv_json().await;
        assert_eq!(err["type"], "error");
        assert_eq!(err["request_id"], req_unknown.to_string());
        assert_eq!(err["payload"]["code"], "internal");
        assert_eq!(err["payload"]["retryable"], true);

        h.shutdown().await;
    }

    /// Runs a test on paused time, where a deadline only passes once every task is idle. A busy
    /// loop never gets there, so the whole test also has a wall-clock deadline on its own thread.
    fn run_with_deadline(test: impl Future<Output = ()> + Send + 'static) {
        let (done_tx, done) = std::sync::mpsc::channel();
        let thread = std::thread::spawn(move || {
            let _done_tx = done_tx;
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .start_paused(true)
                .build()
                .unwrap()
                .block_on(async { tokio::time::timeout(Duration::from_secs(30), test).await })
                .expect("the test is blocked");
        });
        // The sender is dropped when the test ends, also by a panic.
        assert_eq!(
            done.recv_timeout(Duration::from_secs(30)),
            Err::<(), _>(std::sync::mpsc::RecvTimeoutError::Disconnected),
            "the test is stuck in a busy loop"
        );
        if let Err(panic) = thread.join() {
            std::panic::resume_unwind(panic);
        }
    }

    /// Helpers for wakes interrupted by inbound frames (`BE-014`, `BE-026`, `PRO-035`).
    impl Harness {
        /// Starts a connection that is caught up at head 0 after one page query.
        async fn start_live() -> Self {
            let mut h = Self::start();
            h.hello(0).await;
            let caught_up = h.recv_json().await;
            assert_eq!(caught_up["type"], "sync.caught_up");
            assert_eq!(caught_up["payload"]["head"], 0);
            assert_eq!(h.sync.page_calls(), 1);
            h
        }

        async fn hello(&self, cursor: u64) {
            self.send_json(json!({
                "version": 1,
                "type": "sync.hello",
                "request_id": Uuid::now_v7(),
                "payload": { "cursor": cursor }
            }))
            .await;
        }

        fn commit_events(&self, seqs: std::ops::RangeInclusive<u64>) {
            for seq in seqs {
                let msg = 100 + u128::from(seq);
                self.sync
                    .push_event(msg_event(self.identity.user_id, seq, 10, msg, seq));
            }
        }

        async fn wake(&self, head: u64) {
            self.wake_bus
                .publish(self.identity.user_id, EventSeq(head))
                .await
                .unwrap();
        }

        async fn expect_events(&mut self, seqs: std::ops::RangeInclusive<u64>) {
            for seq in seqs {
                let event = self.recv_json().await;
                assert_eq!(event["type"], "event", "expected event {seq}: {event}");
                assert_eq!(event["payload"]["event_seq"], seq);
            }
        }

        /// Sends a frame and waits for its reply. The connection has then handled the frame, and
        /// nothing else was sent before the reply.
        async fn interrupt(&mut self, frame_type: &str, payload: Value, reply_type: &str) {
            let request_id = Uuid::now_v7();
            self.send_json(json!({
                "version": 1,
                "type": frame_type,
                "request_id": request_id,
                "payload": payload
            }))
            .await;
            let reply = self.recv_json().await;
            assert_eq!(reply["type"], reply_type, "unexpected frame: {reply}");
            assert_eq!(reply["request_id"], request_id.to_string());
        }

        async fn interrupt_with_send(&mut self) {
            let payload = json!({
                "client_message_id": Uuid::now_v7(),
                "conversation_id": Uuid::from_u128(10),
                "content_type": "text/plain",
                "body": "hello"
            });
            self.interrupt("message.send", payload, "message.accepted")
                .await;
        }

        /// Commits and wakes `seq` as a marker: it must be the next frame, after one page query.
        async fn expect_only_marker(&mut self, seq: u64) {
            let calls = self.sync.page_calls();
            self.commit_events(seq..=seq);
            self.wake(seq).await;
            self.expect_events(seq..=seq).await;
            self.interrupt_with_send().await;
            assert_eq!(self.sync.page_calls(), calls + 1);
        }
    }

    #[test]
    fn wake_interrupted_by_an_inbound_frame_is_delivered_exactly_once() {
        run_with_deadline(async {
            let mut h = Harness::start_live().await;
            let mut gate = h.sync.gate_pages();
            h.commit_events(1..=1);
            h.wake(1).await;
            assert_eq!(gate.entered().await, EventSeq(0));

            h.interrupt_with_send().await;

            // No other wake and no reconnect: the event must still arrive.
            h.sync.open_gate(&gate);
            h.expect_events(1..=1).await;
            assert_eq!(h.sync.page_calls(), 3);
            h.expect_only_marker(2).await;
            h.shutdown().await;
        });
    }

    #[test]
    fn wake_interrupted_repeatedly_is_delivered_in_order_with_one_page_per_interruption() {
        run_with_deadline(async {
            let mut h = Harness::start_live().await;
            h.sync.state.lock().unwrap().page_size = 2;
            let mut gate = h.sync.gate_pages();
            h.commit_events(1..=5);
            h.wake(5).await;

            // A rejected hello does not replace the stream, so it must not drop the wake either.
            for (frame_type, payload) in [
                ("sync.hello", json!({ "wrong": true })),
                ("sync.ack", json!({ "wrong": true })),
                ("error", json!({})),
            ] {
                assert_eq!(gate.entered().await, EventSeq(0));
                h.interrupt(frame_type, payload, "error").await;
            }
            assert_eq!(gate.entered().await, EventSeq(0));
            h.interrupt_with_send().await;
            assert_eq!(gate.entered().await, EventSeq(0));
            assert_eq!(h.sync.page_calls(), 1 + 5);

            h.sync.open_gate(&gate);
            h.expect_events(1..=5).await;
            assert_eq!(h.sync.page_calls(), 1 + 5 + 2);
            h.expect_only_marker(6).await;
            h.shutdown().await;
        });
    }

    #[test]
    fn wake_interrupted_between_pages_resumes_after_the_last_sent_event() {
        run_with_deadline(async {
            let mut h = Harness::start_live().await;
            h.sync.state.lock().unwrap().page_size = 2;
            let mut gate = h.sync.gate_pages();
            h.commit_events(1..=5);
            h.wake(5).await;
            assert_eq!(gate.entered().await, EventSeq(0));
            gate.release_one();
            h.expect_events(1..=2).await;
            assert_eq!(gate.entered().await, EventSeq(2));

            h.interrupt_with_send().await;

            assert_eq!(gate.entered().await, EventSeq(2));
            h.sync.open_gate(&gate);
            h.expect_events(3..=5).await;
            assert_eq!(h.sync.page_calls(), 5);
            h.expect_only_marker(6).await;
            h.shutdown().await;
        });
    }

    #[test]
    fn wakes_published_while_a_page_is_blocked_need_one_more_catch_up_at_most() {
        run_with_deadline(async {
            for interrupted in [false, true] {
                let mut h = Harness::start_live().await;
                let mut gate = h.sync.gate_pages();
                h.commit_events(1..=1);
                h.wake(1).await;
                assert_eq!(gate.entered().await, EventSeq(0));

                // The blocked page was read before these commits and cannot contain them.
                for seq in 2..=4 {
                    h.commit_events(seq..=seq);
                    h.wake(seq).await;
                }
                if interrupted {
                    // The repeated page reads all four events, so the later wakes are covered.
                    h.interrupt_with_send().await;
                    assert_eq!(gate.entered().await, EventSeq(0));
                }
                h.sync.open_gate(&gate);
                h.expect_events(1..=4).await;
                assert_eq!(h.sync.page_calls(), 3);
                h.expect_only_marker(5).await;
                h.shutdown().await;
            }
        });
    }

    #[test]
    fn older_wake_after_a_newer_one_does_not_hide_the_newer_event() {
        run_with_deadline(async {
            let mut h = Harness::start_live().await;
            let mut gate = h.sync.gate_pages();
            h.commit_events(1..=1);
            h.wake(1).await;
            assert_eq!(gate.entered().await, EventSeq(0));

            // A retried outbox row publishes its older head last.
            h.commit_events(2..=2);
            h.wake(2).await;
            h.wake(1).await;
            h.sync.open_gate(&gate);
            h.expect_events(1..=2).await;
            assert_eq!(h.sync.page_calls(), 3);
            h.expect_only_marker(3).await;
            h.shutdown().await;
        });
    }

    #[test]
    fn reset_drops_an_interrupted_wake_and_a_new_hello_misses_nothing() {
        run_with_deadline(async {
            let mut h = Harness::start_live().await;
            h.sync.state.lock().unwrap().reset_if_after_above_or_lag = Some(0);
            let mut gate = h.sync.gate_pages();
            h.commit_events(1..=1);
            h.wake(1).await;
            assert_eq!(gate.entered().await, EventSeq(0));
            h.interrupt_with_send().await;
            assert_eq!(gate.entered().await, EventSeq(0));

            // A wake during the reset belongs to the stream that ends here.
            h.commit_events(2..=2);
            h.wake(2).await;
            h.sync.open_gate(&gate);
            let reset = h.recv_json().await;
            assert_eq!(reset["type"], "sync.reset_required");
            assert_eq!(reset["payload"]["head"], 1);
            h.sync.state.lock().unwrap().reset_if_after_above_or_lag = None;

            // Nothing is paged or sent before the client says hello again.
            h.commit_events(3..=3);
            h.wake(3).await;
            h.interrupt_with_send().await;
            h.interrupt_with_send().await;
            assert_eq!(h.sync.page_calls(), 3);

            // A wake while the new hello is paging belongs to the new stream.
            let mut gate = h.sync.gate_pages();
            h.hello(1).await;
            assert_eq!(gate.entered().await, EventSeq(1));
            h.commit_events(4..=4);
            h.wake(4).await;
            h.sync.open_gate(&gate);
            h.expect_events(2..=3).await;
            let caught_up = h.recv_json().await;
            assert_eq!(caught_up["type"], "sync.caught_up");
            assert_eq!(caught_up["payload"]["head"], 3);
            h.expect_events(4..=4).await;
            assert_eq!(h.sync.page_calls(), 5);
            h.expect_only_marker(5).await;
            h.shutdown().await;
        });
    }

    #[test]
    fn new_hello_replaces_an_interrupted_wake_even_when_its_page_fails() {
        run_with_deadline(async {
            for fails in [false, true] {
                let mut h = Harness::start_live().await;
                let mut gate = h.sync.gate_pages();
                h.commit_events(1..=1);
                h.wake(1).await;
                assert_eq!(gate.entered().await, EventSeq(0));

                h.sync.state.lock().unwrap().fail_pages = fails;
                h.hello(0).await;
                assert_eq!(gate.entered().await, EventSeq(0));
                h.sync.open_gate(&gate);
                if fails {
                    // Only the hello fails: the replaced wake adds no page and no second error.
                    let error = h.recv_json().await;
                    assert_eq!(error["payload"]["code"], "internal");
                    assert!(error.get("request_id").is_some());
                    h.interrupt_with_send().await;
                    h.sync.state.lock().unwrap().fail_pages = false;
                    assert_eq!(h.sync.page_calls(), 3);
                    h.commit_events(2..=2);
                    h.wake(2).await;
                    h.expect_events(1..=2).await;
                } else {
                    h.expect_events(1..=1).await;
                    assert_eq!(h.recv_json().await["type"], "sync.caught_up");
                    assert_eq!(h.sync.page_calls(), 3);
                }
                h.expect_only_marker(3 - u64::from(!fails)).await;
                h.shutdown().await;
            }
        });
    }

    #[test]
    fn wake_paging_error_is_reported_once_and_the_next_wake_catches_up() {
        run_with_deadline(async {
            let mut h = Harness::start_live().await;
            let mut gate = h.sync.gate_pages();
            h.commit_events(1..=1);
            h.wake(1).await;
            assert_eq!(gate.entered().await, EventSeq(0));
            h.sync.state.lock().unwrap().fail_pages = true;
            h.interrupt_with_send().await;
            assert_eq!(gate.entered().await, EventSeq(0));
            h.sync.open_gate(&gate);

            let error = h.recv_json().await;
            assert_eq!(error["type"], "error");
            assert_eq!(error["payload"]["code"], "internal");
            assert_eq!(error["payload"]["retryable"], true);
            assert!(error.get("request_id").is_none());

            // Every page still fails, so a retry loop would send more errors and count more pages.
            h.interrupt_with_send().await;
            h.interrupt_with_send().await;
            assert_eq!(h.sync.page_calls(), 3);

            h.sync.state.lock().unwrap().fail_pages = false;
            h.commit_events(2..=2);
            h.wake(2).await;
            h.expect_events(1..=2).await;
            assert_eq!(h.sync.page_calls(), 4);
            h.expect_only_marker(3).await;
            h.shutdown().await;
        });
    }
}
