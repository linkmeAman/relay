//! WebSocket frame dispatch and wake-driven event streaming (`ADR-015`, `ADR-017`, `PRO-007`..`PRO-038`).

use std::{future::Future, io, sync::Arc, time::Duration};

use relay_domain::{DeviceId, EventSeq, UserId};
use relay_protocol::{
    CloseCode, ConversationRead, Envelope, ErrorCode, ErrorFrame, Event,
    EventType as WireEventType, FrameType, MessageAccepted, MessageSend, PROTOCOL_VERSION, SyncAck,
    SyncCaughtUp, SyncHello, SyncResetRequired,
    limits::{MAX_FRAME_BYTES, SYNC_PAGE_SIZE},
};
use serde::{Deserialize, Serialize};
use sqlx::types::Uuid;
use time::{UtcOffset, format_description::well_known::Rfc3339};
use tokio::sync::watch;

use crate::{
    infrastructure::outbox::WakeBus,
    modules::{
        devices::InactiveCause,
        messaging::{
            ContentType, MessageBody, MessagingError, MessagingPorts, MessagingService,
            SendCommand, SendOutcome,
        },
        receipts::ReceiptsError,
        sync::{EventPage, EventType as SyncEventType, SyncError, SyncRepository, SyncService},
        uow::UnitOfWork,
    },
};

use super::{
    ConnectionHandle, ConnectionIdentity, WsFrame,
    connection::InboundHandler,
    metrics::{NoopSafetyPollMetrics, SafetyPollMetrics, SafetyPollOutcome},
    rate_limit::{SendLimiter, retry_after_ms},
    receipts::{ReceiptOperation, ReceiptWriter},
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
pub struct WsHandler<M, S, R, W> {
    identity: ConnectionIdentity,
    messaging: Arc<M>,
    sync: Arc<S>,
    receipts: Arc<R>,
    wake_bus: Arc<W>,
    send_limiter: SendLimiter,
    handle: ConnectionHandle,
    wake_rx: Option<watch::Receiver<Option<EventSeq>>>,
    last_sent: Option<EventSeq>,
    /// Head of a wake already taken from `wake_rx`; a page is owed while this is set.
    pending_wake: Option<EventSeq>,
    poll_position: Option<EventSeq>,
    poll_active: bool,
    poll_behind: bool,
    poll_metrics: Arc<dyn SafetyPollMetrics>,
    closing: bool,
    require_whole_author_parked: bool,
}

/// Result of reading and queueing one page of the event log.
enum PageOutcome {
    /// The log continues after this cursor.
    More(EventSeq),
    CaughtUp {
        head: EventSeq,
    },
    /// Streaming ended, with the reset or error frame to send unless the outbound queue is gone.
    Stopped(Option<WsFrame>),
    PollError,
    Reset(WsFrame),
}

impl<M, S, R, W> WsHandler<M, S, R, W>
where
    M: MessageSender,
    S: EventSyncer,
    R: ReceiptWriter,
    W: WakeBus + 'static,
{
    /// Creates a new handler bound to an authenticated connection and its bounded outbound handle.
    ///
    /// `send_limiter` must be the process-wide limiter so one user's devices share a bucket (`SEC-020`).
    pub fn new(
        identity: ConnectionIdentity,
        messaging: Arc<M>,
        sync: Arc<S>,
        receipts: Arc<R>,
        wake_bus: Arc<W>,
        send_limiter: SendLimiter,
        handle: ConnectionHandle,
    ) -> Self {
        Self {
            identity,
            messaging,
            sync,
            receipts,
            wake_bus,
            send_limiter,
            handle,
            wake_rx: None,
            last_sent: None,
            pending_wake: None,
            poll_position: None,
            poll_active: false,
            poll_behind: false,
            poll_metrics: Arc::new(NoopSafetyPollMetrics),
            closing: false,
            require_whole_author_parked: false,
        }
    }

    pub(super) fn with_deletion_gate(mut self, required: bool) -> Self {
        self.require_whole_author_parked = required;
        self
    }

    pub(super) fn with_poll_metrics(mut self, metrics: Arc<dyn SafetyPollMetrics>) -> Self {
        self.poll_metrics = metrics;
        self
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
                    MessagingError::NotFound => (ErrorCode::Forbidden, "Message not sent"),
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

        if self.require_whole_author_parked && hello.whole_author_parked != Some(true) {
            let err = error_frame(
                request_id,
                ErrorCode::UnsupportedVersion,
                "unsupported protocol version",
            )?;
            self.handle
                .trigger_close_with_preface(err, CloseCode::ProtocolViolation);
            self.closing = true;
            return Ok(None);
        }

        // This hello replaces the stream an owed page belonged to and pages the log itself;
        // wakes published from here on stay unseen in `wake_rx`.
        self.pending_wake = None;
        self.poll_position = None;
        self.poll_active = false;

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

        let mut cursor = hello.cursor;
        loop {
            match self.send_page(cursor, request_id, false).await? {
                PageOutcome::More(next) => {
                    cursor = next;
                    // Let `write_frames` drain the bounded outbound queue between pages.
                    tokio::task::yield_now().await;
                }
                PageOutcome::CaughtUp { head } => {
                    let frame = encode_envelope(
                        FrameType::SyncCaughtUp,
                        request_id,
                        SyncCaughtUp { head },
                    )?;
                    if self.send_outbound(frame) {
                        self.poll_position = Some(head);
                    }
                    return Ok(None);
                }
                PageOutcome::Stopped(frame) => return Ok(frame),
                PageOutcome::PollError => return Ok(None),
                PageOutcome::Reset(frame) => return Ok(Some(frame)),
            }
        }
    }

    /// Ends live delivery until the next hello.
    fn stop_stream(&mut self) {
        self.last_sent = None;
        self.wake_rx = None;
        self.pending_wake = None;
        self.poll_position = None;
        self.poll_active = false;
    }

    /// Reads one page after `cursor` and queues its events (`BE-014`).
    async fn send_page(
        &mut self,
        mut cursor: EventSeq,
        request_id: Option<Uuid>,
        poll: bool,
    ) -> io::Result<PageOutcome> {
        let page = match self
            .sync
            .page(self.identity.user_id, cursor, SYNC_PAGE_SIZE)
            .await
        {
            Ok(page) => page,
            Err(SyncError::Storage(_)) if poll => return Ok(PageOutcome::PollError),
            Err(SyncError::ResetRequired { head }) => {
                self.stop_stream();
                return Ok(PageOutcome::Reset(encode_envelope(
                    FrameType::SyncResetRequired,
                    request_id,
                    SyncResetRequired { head: Some(head) },
                )?));
            }
            Err(
                err @ (SyncError::Storage(_)
                | SyncError::CounterBehindEvent
                | SyncError::Unrepresentable { .. }),
            ) => {
                // `SyncService` logs the others itself, without the device (`ADR-056`).
                if matches!(err, SyncError::Storage(_)) {
                    tracing::error!(
                        user_id = %self.identity.user_id,
                        device_id = %self.identity.device_id,
                        "sync page failed"
                    );
                }
                if self.last_sent.is_none() {
                    self.wake_rx = None;
                }
                return Ok(PageOutcome::Stopped(Some(error_frame(
                    request_id,
                    ErrorCode::Internal,
                    "internal error",
                )?)));
            }
        };

        let prev_cursor = cursor;
        for ev in page.events {
            let contact_changed = ev.event_type == SyncEventType::ContactChanged;
            let wire_event = Event {
                event_seq: ev.event_seq,
                event_type: match ev.event_type {
                    SyncEventType::MessageNew => WireEventType::MessageNew,
                    SyncEventType::MessageDelivered => WireEventType::MessageDelivered,
                    SyncEventType::MessageRead => WireEventType::MessageRead,
                    SyncEventType::MessageParked => WireEventType::MessageParked,
                    SyncEventType::ConversationCreated => WireEventType::ConversationCreated,
                    SyncEventType::ContactChanged => WireEventType::ContactChanged,
                },
                conversation_id: ev.conversation_id,
                message_id: if contact_changed { None } else { ev.message_id },
                sequence_number: if contact_changed {
                    None
                } else {
                    ev.sequence_number
                },
                actor_id: if contact_changed { None } else { ev.actor_id },
            };
            let frame = encode_envelope(FrameType::Event, None, wire_event)?;
            if !self.send_outbound(frame) {
                return Ok(PageOutcome::Stopped(None));
            }
            // No `.await` between queueing the event and this update: a dropped future can
            // neither repeat nor skip an event.
            cursor = ev.event_seq;
            self.last_sent = Some(ev.event_seq);
            if self.poll_position.is_some() {
                self.poll_position = Some(ev.event_seq);
            }
            if poll {
                self.poll_behind = true;
            }
        }

        if page.caught_up {
            self.last_sent = Some(self.last_sent.map_or(page.head, |sent| sent.max(page.head)));
            return Ok(PageOutcome::CaughtUp { head: page.head });
        }

        if cursor == prev_cursor {
            tracing::error!(
                user_id = %self.identity.user_id,
                cursor = cursor.0,
                head = page.head.0,
                "sync page returned empty non-caught-up batch"
            );
            return Ok(PageOutcome::Stopped(Some(error_frame(
                request_id,
                ErrorCode::Internal,
                "internal error",
            )?)));
        }

        Ok(PageOutcome::More(cursor))
    }

    async fn handle_sync_ack(
        &mut self,
        request_id: Option<Uuid>,
        payload: serde_json::Value,
    ) -> io::Result<Option<WsFrame>> {
        let Ok(req) = serde_json::from_value::<SyncAck>(payload) else {
            tracing::debug!(
                device_id = %self.identity.device_id,
                request_id = request_id.map(|id| id.to_string()).as_deref().unwrap_or("none"),
                operation = ReceiptOperation::Ack.as_str(),
                "invalid sync.ack payload"
            );
            return Ok(Some(error_frame(
                request_id,
                ErrorCode::InvalidFrame,
                "invalid sync.ack payload",
            )?));
        };
        match self
            .receipts
            .ack_cursor(self.identity.user_id, self.identity.device_id, req.cursor)
            .await
        {
            Ok(_) => Ok(None),
            Err(err) => self.map_receipts_error(ReceiptOperation::Ack, request_id, err),
        }
    }

    async fn handle_conversation_read(
        &mut self,
        request_id: Option<Uuid>,
        payload: serde_json::Value,
    ) -> io::Result<Option<WsFrame>> {
        let Ok(req) = serde_json::from_value::<ConversationRead>(payload) else {
            tracing::debug!(
                device_id = %self.identity.device_id,
                request_id = request_id.map(|id| id.to_string()).as_deref().unwrap_or("none"),
                operation = ReceiptOperation::Read.as_str(),
                "invalid conversation.read payload"
            );
            return Ok(Some(error_frame(
                request_id,
                ErrorCode::InvalidFrame,
                "invalid conversation.read payload",
            )?));
        };
        match self
            .receipts
            .mark_read(
                self.identity.user_id,
                self.identity.device_id,
                req.conversation_id,
                req.last_read_sequence,
            )
            .await
        {
            Ok(_) => Ok(None),
            Err(err) => self.map_receipts_error(ReceiptOperation::Read, request_id, err),
        }
    }

    fn map_receipts_error(
        &mut self,
        operation: ReceiptOperation,
        request_id: Option<Uuid>,
        err: ReceiptsError,
    ) -> io::Result<Option<WsFrame>> {
        let req_id = request_id.map(|id| id.to_string());
        let req_id = req_id.as_deref().unwrap_or("none");
        let op = operation.as_str();
        match err {
            ReceiptsError::InvalidCursor => {
                tracing::debug!(
                    device_id = %self.identity.device_id,
                    request_id = req_id,
                    operation = op,
                    "receipt cursor above head"
                );
                Ok(Some(error_frame(
                    request_id,
                    ErrorCode::InvalidFrame,
                    "invalid ack cursor",
                )?))
            }
            ReceiptsError::InvalidReadSequence => {
                tracing::debug!(
                    device_id = %self.identity.device_id,
                    request_id = req_id,
                    operation = op,
                    "read sequence above conversation head"
                );
                Ok(Some(error_frame(
                    request_id,
                    ErrorCode::InvalidFrame,
                    "invalid read sequence",
                )?))
            }
            ReceiptsError::NotFound => {
                tracing::debug!(
                    device_id = %self.identity.device_id,
                    request_id = req_id,
                    operation = op,
                    "conversation not found for receipt caller"
                );
                Ok(Some(error_frame(
                    request_id,
                    ErrorCode::Forbidden,
                    "not a member of conversation",
                )?))
            }
            ReceiptsError::ResetRequired { head } => {
                tracing::debug!(
                    device_id = %self.identity.device_id,
                    request_id = req_id,
                    operation = op,
                    "receipt cursor requires sync reset"
                );
                self.stop_stream();
                Ok(Some(encode_envelope(
                    FrameType::SyncResetRequired,
                    request_id,
                    SyncResetRequired { head: Some(head) },
                )?))
            }
            ReceiptsError::Inactive(cause) => match cause {
                InactiveCause::DeviceRevoked | InactiveCause::UserDeleted => {
                    tracing::debug!(
                        device_id = %self.identity.device_id,
                        request_id = req_id,
                        operation = op,
                        "refusing receipt request from inactive caller"
                    );
                    self.closing = true;
                    Ok(Some(WsFrame::Close(Some(
                        CloseCode::SessionRevoked.as_u16(),
                    ))))
                }
                InactiveCause::UnknownDevice => {
                    tracing::error!(
                        device_id = %self.identity.device_id,
                        request_id = req_id,
                        operation = op,
                        "receipt caller device missing or not owned"
                    );
                    self.closing = true;
                    Ok(Some(WsFrame::Close(Some(CloseCode::Unauthorized.as_u16()))))
                }
            },
            ReceiptsError::Storage(_) => {
                tracing::error!(
                    device_id = %self.identity.device_id,
                    request_id = req_id,
                    operation = op,
                    "receipt storage failed"
                );
                Ok(Some(error_frame(
                    request_id,
                    ErrorCode::Internal,
                    "internal error",
                )?))
            }
        }
    }

    fn send_outbound(&self, frame: WsFrame) -> bool {
        self.handle.try_send(frame).is_ok()
    }
}

impl<M, S, R, W> InboundHandler for WsHandler<M, S, R, W>
where
    M: MessageSender,
    S: EventSyncer,
    R: ReceiptWriter,
    W: WakeBus + 'static,
{
    fn poll_phase(&self) -> Duration {
        Duration::from_nanos((self.identity.device_id.0.as_u128() % 15_000_000_000) as u64)
    }

    fn poll_pending(&self) -> bool {
        self.poll_active
    }

    async fn safety_poll(&mut self, start: bool) -> io::Result<()> {
        if start {
            self.poll_behind = false;
            if self.poll_position.is_none() {
                self.poll_metrics.record_poll(SafetyPollOutcome::NoPosition);
                return Ok(());
            }
            self.poll_active = true;
        }
        let Some(position) = self.poll_position else {
            self.poll_active = false;
            return Ok(());
        };
        let outcome = match self.send_page(position, None, true).await? {
            PageOutcome::More(_) => {
                tokio::task::yield_now().await;
                return Ok(());
            }
            PageOutcome::CaughtUp { .. } => {
                if self.poll_behind {
                    SafetyPollOutcome::Behind
                } else {
                    SafetyPollOutcome::Current
                }
            }
            PageOutcome::Reset(frame) => {
                let _ = self.send_outbound(frame);
                SafetyPollOutcome::Reset
            }
            PageOutcome::PollError => SafetyPollOutcome::Error,
            PageOutcome::Stopped(Some(frame)) => {
                let _ = self.send_outbound(frame);
                SafetyPollOutcome::Error
            }
            PageOutcome::Stopped(None) => return Ok(()),
        };
        self.poll_active = false;
        self.poll_metrics.record_poll(outcome);
        Ok(())
    }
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
            self.handle
                .trigger_close_with_preface(err, CloseCode::ProtocolViolation);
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
            FrameType::SyncAck => {
                self.handle_sync_ack(envelope.request_id, envelope.payload)
                    .await
            }
            FrameType::ConversationRead => {
                self.handle_conversation_read(envelope.request_id, envelope.payload)
                    .await
            }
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

    /// Cancellation safe (`BE-026`): there is no `.await` between taking a head from `wake_rx` and
    /// storing it. Heads that `last_sent` already covers owe no page.
    async fn next_wake(&mut self) -> io::Result<()> {
        while self.pending_wake.is_none() {
            let Some(rx) = self.wake_rx.as_mut() else {
                return std::future::pending().await;
            };
            if rx.changed().await.is_err() {
                self.wake_rx = None;
                continue;
            }
            let wake_head = *rx.borrow_and_update();
            self.pending_wake =
                wake_head.filter(|head| self.last_sent.is_some_and(|sent| *head > sent));
        }
        Ok(())
    }

    async fn catch_up(&mut self) -> io::Result<()> {
        let Some(last_sent) = self.last_sent else {
            self.pending_wake = None;
            return Ok(());
        };
        match self.send_page(last_sent, None, false).await? {
            // The next page stays owed. Let `write_frames` drain the bounded outbound queue first.
            PageOutcome::More(_) => {
                tokio::task::yield_now().await;
                return Ok(());
            }
            PageOutcome::CaughtUp { .. } | PageOutcome::Stopped(None) => {}
            PageOutcome::Stopped(Some(frame)) => {
                let _ = self.send_outbound(frame);
            }
            PageOutcome::PollError => {}
            PageOutcome::Reset(frame) => {
                let _ = self.send_outbound(frame);
            }
        }
        // Also after a paging error, so a failing query cannot spin: clients reconnect on the
        // retryable `internal` frame, any later wake pages from `last_sent` again, and the rest is
        // left to the next safety poll.
        self.pending_wake = None;
        Ok(())
    }
}

/// Client→server frame types whose envelopes `PRO-007` validates before dispatch.
fn is_client_request(frame_type: FrameType) -> bool {
    matches!(
        frame_type,
        FrameType::MessageSend
            | FrameType::SyncHello
            | FrameType::SyncAck
            | FrameType::ConversationRead
            | FrameType::AuthRefresh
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
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use crate::{
        infrastructure::outbox::{InProcessWakeBus, OutboxError},
        modules::{
            receipts::{AckOutcome, ReadOutcome},
            sync::{NewUserEvent, UnrepresentableReason, UserEvent},
            uow::StorageError,
        },
        transport::ws::{
            ConnectionRegistry, FrameSink, FrameSource, InMemoryReceiptMetrics, MeteredReceipts,
            ReceiptOperation, ReceiptOutcome,
            connection::{CLOSE_TIMEOUT, IDLE_TIMEOUT, spawn_with},
            test_wait::{run_with_deadline, run_with_paused_limit},
        },
    };
    use relay_domain::{ClientMessageId, ConversationId, MessageId, SequenceNumber, SessionId};
    use serde_json::{Value, json};
    use std::{
        collections::{HashMap, VecDeque},
        sync::Mutex,
        time::Duration,
    };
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

    struct NoUow;

    impl UnitOfWork for NoUow {
        type Tx = ();

        async fn begin(&self) -> Result<(), StorageError> {
            Ok(())
        }

        async fn commit(&self, _tx: ()) -> Result<(), StorageError> {
            Ok(())
        }
    }

    /// An endless log whose only bad event is `bad_seq`. Each head read takes the next head.
    struct BadEventLog {
        bad_seq: u64,
        heads: Mutex<VecDeque<u64>>,
    }

    impl SyncRepository<()> for BadEventLog {
        async fn next_event_seq(&self, _: &mut (), _: UserId) -> Result<EventSeq, SyncError> {
            Err(SyncError::Storage(StorageError))
        }

        async fn insert_event(
            &self,
            _: &mut (),
            _: UserId,
            _: EventSeq,
            _: &NewUserEvent,
        ) -> Result<(), SyncError> {
            Err(SyncError::Storage(StorageError))
        }

        async fn page_events(
            &self,
            _: &mut (),
            user: UserId,
            after: EventSeq,
            limit: usize,
        ) -> Result<Vec<UserEvent>, SyncError> {
            (after.0 + 1..)
                .take(limit)
                .map(|seq| {
                    if seq == self.bad_seq {
                        return Err(SyncError::Unrepresentable {
                            event_seq: EventSeq(seq),
                            reason: UnrepresentableReason::UnknownEventType,
                        });
                    }
                    Ok(msg_event(user, seq, 10, 100 + u128::from(seq), seq))
                })
                .collect()
        }

        async fn head(&self, _: &mut (), _: UserId) -> Result<EventSeq, SyncError> {
            Ok(EventSeq(self.heads.lock().unwrap().pop_front().unwrap()))
        }
    }

    #[derive(Default)]
    struct FakeSyncState {
        /// Answers instead of this fake, for tests that also need the real paging decisions.
        service: Option<Arc<SyncService<NoUow, BadEventLog>>>,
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

        /// Pages held now: each one keeps its clone of `permits` until its future is dropped.
        fn blocked_pages(&self) -> usize {
            Arc::strong_count(&self.permits) - 2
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
            let (entered_tx, entered) = mpsc::channel(256);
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
            user: UserId,
            after: EventSeq,
            limit: usize,
        ) -> Result<EventPage, SyncError> {
            let service = self.state.lock().unwrap().service.clone();
            if let Some(service) = service {
                self.state.lock().unwrap().page_calls += 1;
                return service.page(user, after, limit).await;
            }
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
        block_close: bool,
    }

    impl FrameSink for Sink {
        async fn send(&mut self, frame: WsFrame) -> io::Result<()> {
            if self.block_close && matches!(frame, WsFrame::Close(_)) {
                std::future::pending::<()>().await;
            }
            self.frames.send(frame).await.map_err(io::Error::other)
        }

        async fn close(&mut self, code: CloseCode) -> io::Result<()> {
            self.send(WsFrame::Close(Some(code.as_u16()))).await
        }
    }

    #[derive(Default)]
    struct FakeReceiptsState {
        ack_calls: Vec<(UserId, DeviceId, EventSeq)>,
        read_calls: Vec<(UserId, DeviceId, ConversationId, SequenceNumber)>,
        ack_results: VecDeque<Result<AckOutcome, ReceiptsError>>,
        read_results: VecDeque<Result<ReadOutcome, ReceiptsError>>,
        gate: Option<(mpsc::Sender<()>, Arc<Semaphore>)>,
    }

    #[derive(Default)]
    struct FakeReceipts {
        state: Mutex<FakeReceiptsState>,
    }

    struct ReceiptGate {
        entered: mpsc::Receiver<()>,
        permits: Arc<Semaphore>,
    }

    impl ReceiptGate {
        async fn entered(&mut self) {
            tokio::time::timeout(Duration::from_secs(2), self.entered.recv())
                .await
                .expect("a receipt call must start")
                .unwrap();
        }

        fn release_one(&self) {
            self.permits.add_permits(1);
        }

        fn blocked_calls(&self) -> usize {
            Arc::strong_count(&self.permits) - 2
        }
    }

    impl FakeReceipts {
        fn push_ack_result(&self, res: Result<AckOutcome, ReceiptsError>) {
            self.state.lock().unwrap().ack_results.push_back(res);
        }

        fn push_read_result(&self, res: Result<ReadOutcome, ReceiptsError>) {
            self.state.lock().unwrap().read_results.push_back(res);
        }

        fn ack_calls(&self) -> Vec<(UserId, DeviceId, EventSeq)> {
            self.state.lock().unwrap().ack_calls.clone()
        }

        fn read_calls(&self) -> Vec<(UserId, DeviceId, ConversationId, SequenceNumber)> {
            self.state.lock().unwrap().read_calls.clone()
        }

        fn gate_calls(&self) -> ReceiptGate {
            let (entered_tx, entered) = mpsc::channel(256);
            let permits = Arc::new(Semaphore::new(0));
            self.state.lock().unwrap().gate = Some((entered_tx, Arc::clone(&permits)));
            ReceiptGate { entered, permits }
        }

        fn open_gate(&self, gate: &ReceiptGate) {
            self.state.lock().unwrap().gate = None;
            gate.release_one();
        }
    }

    impl ReceiptWriter for FakeReceipts {
        async fn ack_cursor(
            &self,
            caller: UserId,
            caller_device: DeviceId,
            cursor: EventSeq,
        ) -> Result<AckOutcome, ReceiptsError> {
            let (gate, res) = {
                let mut state = self.state.lock().unwrap();
                state.ack_calls.push((caller, caller_device, cursor));
                let res = state.ack_results.pop_front().unwrap_or(Ok(AckOutcome {
                    cursor,
                    prev_max: EventSeq(0),
                    advanced_conversations: 0,
                    receipts_emitted: 0,
                }));
                (state.gate.clone(), res)
            };
            if let Some((entered, permits)) = gate {
                entered.try_send(()).unwrap();
                permits.acquire().await.unwrap().forget();
            }
            res
        }

        async fn mark_read(
            &self,
            caller: UserId,
            caller_device: DeviceId,
            conversation_id: ConversationId,
            requested: SequenceNumber,
        ) -> Result<ReadOutcome, ReceiptsError> {
            let (gate, res) = {
                let mut state = self.state.lock().unwrap();
                state
                    .read_calls
                    .push((caller, caller_device, conversation_id, requested));
                let res = state.read_results.pop_front().unwrap_or(Ok(ReadOutcome {
                    last_read_sequence: requested,
                    advanced: true,
                }));
                (state.gate.clone(), res)
            };
            if let Some((entered, permits)) = gate {
                entered.try_send(()).unwrap();
                permits.acquire().await.unwrap().forget();
            }
            res
        }
    }

    impl ReceiptWriter for Arc<FakeReceipts> {
        async fn ack_cursor(
            &self,
            caller: UserId,
            caller_device: DeviceId,
            cursor: EventSeq,
        ) -> Result<AckOutcome, ReceiptsError> {
            (**self).ack_cursor(caller, caller_device, cursor).await
        }

        async fn mark_read(
            &self,
            caller: UserId,
            caller_device: DeviceId,
            conversation_id: ConversationId,
            requested: SequenceNumber,
        ) -> Result<ReadOutcome, ReceiptsError> {
            (**self)
                .mark_read(caller, caller_device, conversation_id, requested)
                .await
        }
    }

    struct Harness {
        messaging: Arc<FakeMessaging>,
        sync: Arc<FakeSync>,
        receipts: Arc<FakeReceipts>,
        receipt_metrics: Arc<InMemoryReceiptMetrics>,
        poll_metrics: Arc<PollCounts>,
        wake_bus: Arc<InProcessWakeBus>,
        registry: ConnectionRegistry,
        tasks: JoinSet<io::Result<()>>,
        drain: CancellationToken,
        in_tx: mpsc::Sender<io::Result<WsFrame>>,
        out_rx: mpsc::Receiver<WsFrame>,
        identity: ConnectionIdentity,
        handle: ConnectionHandle,
    }

    impl Harness {
        fn start() -> Self {
            Self::start_with(false)
        }

        fn start_with(block_close: bool) -> Self {
            Self::start_with_gate(block_close, false)
        }

        fn start_with_gate(block_close: bool, gate: bool) -> Self {
            let identity = ConnectionIdentity {
                user_id: UserId(Uuid::from_u128(1)),
                // The device ID gives this harness a 7-second poll phase.
                device_id: DeviceId(Uuid::from_u128(7_000_000_000)),
                session_id: SessionId(Uuid::from_u128(3)),
                family: None,
            };
            let messaging = Arc::new(FakeMessaging::default());
            let sync = Arc::new(FakeSync::default());
            let receipts = Arc::new(FakeReceipts::default());
            let receipt_metrics = Arc::new(InMemoryReceiptMetrics::default());
            let poll_metrics = Arc::new(PollCounts::default());
            let metered_receipts = Arc::new(MeteredReceipts::new(
                Arc::clone(&receipts),
                Arc::clone(&receipt_metrics),
            ));
            let wake_bus = Arc::new(InProcessWakeBus::default());
            let registry = ConnectionRegistry::default();
            let mut tasks = JoinSet::new();
            let drain = CancellationToken::new();
            // Larger than in production, so a test can queue a whole flood behind one page.
            let (in_tx, in_rx) = mpsc::channel(256);
            let (out_tx, out_rx) = mpsc::channel(512);
            let m = Arc::clone(&messaging);
            let s = Arc::clone(&sync);
            let r = Arc::clone(&metered_receipts);
            let w = Arc::clone(&wake_bus);
            let poll_sink = Arc::clone(&poll_metrics);
            let handle = spawn_with(
                &mut tasks,
                registry.clone(),
                identity,
                Source(in_rx),
                Sink {
                    frames: out_tx,
                    block_close,
                },
                move |handle| {
                    WsHandler::new(identity, m, s, r, w, SendLimiter::default(), handle)
                        .with_poll_metrics(poll_sink)
                        .with_deletion_gate(gate)
                },
                drain.clone(),
            );
            Self {
                messaging,
                sync,
                receipts,
                receipt_metrics,
                poll_metrics,
                wake_bus,
                registry,
                tasks,
                drain,
                in_tx,
                out_rx,
                identity,
                handle,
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
                include_str!("../../../../../docs/protocol/fixtures/ws/event_contact_changed.json"),
                Event {
                    event_seq: EventSeq(1),
                    event_type: WireEventType::ContactChanged,
                    conversation_id: ConversationId(
                        Uuid::parse_str("019b0000-0000-7000-8000-000000000100").unwrap(),
                    ),
                    message_id: None,
                    sequence_number: None,
                    actor_id: None,
                },
            ),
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
            conversation_id: ConversationId(Uuid::from_u128(conv)),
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

        // Non-member / refused send -> forbidden, neutral text; storage -> internal.
        for (err, expected_code, expected_retryable, expected_message) in [
            (
                MessagingError::NotFound,
                "forbidden",
                false,
                "Message not sent",
            ),
            (
                MessagingError::Storage(StorageError),
                "internal",
                true,
                "internal error",
            ),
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
            assert_eq!(resp["payload"]["message"], expected_message);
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
    async fn server_hello_parses_without_enforcement() {
        let mut h = Harness::start();
        let mut hello: Value = serde_json::from_str(include_str!(
            "../../../../../docs/protocol/fixtures/ws/sync_hello_whole_author_parked.json"
        ))
        .unwrap();
        hello["payload"]["cursor"] = json!(0);
        let capable: relay_protocol::Envelope<SyncHello> =
            serde_json::from_value(hello.clone()).unwrap();
        assert_eq!(capable.payload.whole_author_parked, Some(true));
        h.send_json(hello.clone()).await;
        let answer = h.recv_json().await;
        assert_eq!(answer["type"], "sync.caught_up");
        hello["payload"]
            .as_object_mut()
            .unwrap()
            .remove("whole_author_parked");
        h.send_json(hello).await;
        assert_eq!(h.recv_json().await, answer);
        h.shutdown().await;
    }

    #[tokio::test]
    async fn deletion_gate_rejects_old_hello_and_accepts_capable_hello() {
        let mut old = Harness::start_with_gate(false, true);
        old.sync
            .push_event(msg_event(old.identity.user_id, 1, 10, 101, 1));
        old.send_json(json!({"version": 1, "type": "sync.hello", "request_id": Uuid::now_v7(), "payload": {"cursor": 0}})).await;
        assert_eq!(
            old.recv_json().await["payload"]["code"],
            "unsupported_version"
        );
        assert_eq!(old.recv_close().await, Some(4003));
        old.shutdown().await;

        let mut capable = Harness::start_with_gate(false, true);
        capable.send_json(json!({"version": 1, "type": "sync.hello", "request_id": Uuid::now_v7(), "payload": {"cursor": 0, "whole_author_parked": true}})).await;
        assert_eq!(capable.recv_json().await["type"], "sync.caught_up");
        capable.shutdown().await;
    }

    #[tokio::test]
    async fn sync_hello_pages_all_events_including_conversation_created_and_caught_up() {
        let mut h = Harness::start();
        h.sync.state.lock().unwrap().page_size = 2;
        h.sync.push_event(UserEvent {
            user_id: h.identity.user_id,
            event_seq: EventSeq(1),
            event_type: SyncEventType::ConversationCreated,
            conversation_id: ConversationId(Uuid::from_u128(10)),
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
    async fn parked_event_websocket_fixture() {
        let mut h = Harness::start();
        h.sync.push_event(UserEvent {
            user_id: h.identity.user_id,
            event_seq: EventSeq(1),
            event_type: SyncEventType::MessageParked,
            conversation_id: ConversationId(
                Uuid::parse_str("019b0000-0000-7000-8000-000000000003").unwrap(),
            ),
            message_id: None,
            sequence_number: Some(SequenceNumber(42)),
            actor_id: Some(UserId(
                Uuid::parse_str("019b0000-0000-7000-8000-000000000010").unwrap(),
            )),
            created_at: OffsetDateTime::UNIX_EPOCH,
        });
        h.send_json(json!({
            "version": 1,
            "type": "sync.hello",
            "request_id": Uuid::now_v7(),
            "payload": {"cursor": 0}
        }))
        .await;
        let fixture: Value = serde_json::from_str(include_str!(
            "../../../../../docs/protocol/fixtures/ws/event_message_parked.json"
        ))
        .unwrap();
        assert_eq!(h.recv_json().await, fixture);
        let caught_up = h.recv_json().await;
        assert_eq!(caught_up["type"], "sync.caught_up");
        assert_eq!(caught_up["payload"]["head"], 1);
        h.shutdown().await;
    }

    #[tokio::test]
    async fn contact_changed_reaches_owner_between_events_as_pointer() {
        let mut h = Harness::start();
        h.sync
            .push_event(msg_event(h.identity.user_id, 1, 10, 101, 1));
        h.sync.push_event(UserEvent {
            user_id: h.identity.user_id,
            event_seq: EventSeq(2),
            event_type: SyncEventType::ContactChanged,
            conversation_id: ConversationId(Uuid::from_u128(10)),
            message_id: Some(MessageId(Uuid::from_u128(100))),
            sequence_number: Some(SequenceNumber(99)),
            actor_id: Some(h.identity.user_id),
            created_at: OffsetDateTime::UNIX_EPOCH,
        });
        h.sync
            .push_event(msg_event(h.identity.user_id, 3, 10, 102, 2));
        let request_id = Uuid::now_v7();
        h.send_json(json!({
            "version": 1,
            "type": "sync.hello",
            "request_id": request_id,
            "payload": {"cursor": 0}
        }))
        .await;
        for (seq, kind) in [
            (1, "message.new"),
            (2, "contact.changed"),
            (3, "message.new"),
        ] {
            let frame = h.recv_json().await;
            assert_eq!(frame["type"], "event");
            assert_eq!(frame["payload"]["event_seq"], seq);
            assert_eq!(frame["payload"]["event_type"], kind);
            if seq == 2 {
                assert_eq!(
                    frame["payload"]["conversation_id"],
                    Uuid::from_u128(10).to_string()
                );
                assert!(frame["payload"].get("message_id").is_none());
                assert!(frame["payload"].get("sequence_number").is_none());
                assert!(frame["payload"].get("actor_id").is_none());
            }
        }
        let caught_up = h.recv_json().await;
        assert_eq!(caught_up["type"], "sync.caught_up");
        assert_eq!(caught_up["request_id"], request_id.to_string());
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

    #[tokio::test(start_paused = true)]
    async fn safety_poll_streams_more_than_outbound_buffer_across_pages() {
        let mut h = Harness::start_live().await;
        h.sync.state.lock().unwrap().page_size = 100;
        h.commit_events(1..=320);
        tokio::time::advance(Duration::from_secs(7)).await;
        for expected_seq in 1..=320 {
            let ev = h.recv_json().await;
            assert_eq!(ev["type"], "event");
            assert_eq!(ev["payload"]["event_seq"], expected_seq);
        }
        assert!(h.out_rx.try_recv().is_err());
        h.shutdown().await;
    }

    #[tokio::test]
    async fn sync_hello_reset_required_when_the_cursor_is_ahead_or_too_far_behind() {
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
            Sink {
                frames: out_tx,
                block_close: false,
            },
            |handle| {
                WsHandler::new(
                    identity,
                    Arc::new(FakeMessaging::default()),
                    Arc::new(FakeSync::default()),
                    Arc::new(FakeReceipts::default()),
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
            Sink {
                frames: out_tx,
                block_close: false,
            },
            |handle| {
                WsHandler::new(
                    identity,
                    Arc::new(FakeMessaging::default()),
                    Arc::clone(&sync_service),
                    Arc::new(FakeReceipts::default()),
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
    async fn sync_hello_streams_receipt_events_with_and_without_actor_id_and_reports_a_low_counter()
    {
        let mut h = Harness::start();
        let actor_id = UserId(Uuid::from_u128(0xABCD));
        let conv_id = ConversationId(Uuid::from_u128(10));
        let msg_id = MessageId(Uuid::from_u128(20));

        h.sync.push_event(UserEvent {
            user_id: h.identity.user_id,
            event_seq: EventSeq(1),
            event_type: SyncEventType::MessageDelivered,
            conversation_id: conv_id,
            message_id: Some(msg_id),
            sequence_number: Some(SequenceNumber(42)),
            actor_id: Some(actor_id),
            created_at: OffsetDateTime::UNIX_EPOCH,
        });
        h.sync.push_event(UserEvent {
            user_id: h.identity.user_id,
            event_seq: EventSeq(2),
            event_type: SyncEventType::MessageDelivered,
            conversation_id: conv_id,
            message_id: Some(msg_id),
            sequence_number: Some(SequenceNumber(43)),
            actor_id: None,
            created_at: OffsetDateTime::UNIX_EPOCH,
        });
        h.sync.push_event(UserEvent {
            user_id: h.identity.user_id,
            event_seq: EventSeq(3),
            event_type: SyncEventType::MessageRead,
            conversation_id: conv_id,
            message_id: None,
            sequence_number: Some(SequenceNumber(42)),
            actor_id: Some(actor_id),
            created_at: OffsetDateTime::UNIX_EPOCH,
        });
        h.sync.push_event(UserEvent {
            user_id: h.identity.user_id,
            event_seq: EventSeq(4),
            event_type: SyncEventType::MessageRead,
            conversation_id: conv_id,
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

        // A counter behind a stored event surfaces the retryable `internal` error (`ADR-056`).
        h.sync.state.lock().unwrap().next_error = Some(SyncError::CounterBehindEvent);
        let req_behind = Uuid::now_v7();
        h.send_json(json!({
            "version": 1,
            "type": "sync.hello",
            "request_id": req_behind,
            "payload": { "cursor": 4 }
        }))
        .await;
        let err = h.recv_json().await;
        assert_eq!(err["type"], "error");
        assert_eq!(err["request_id"], req_behind.to_string());
        assert_eq!(err["payload"]["code"], "internal");
        assert_eq!(err["payload"]["retryable"], true);

        h.shutdown().await;
    }

    /// Helpers for wakes and frames that compete for one connection (`BE-014`, `BE-026`, `PRO-035`).
    impl Harness {
        /// Starts a connection that is caught up at head 0 after one page query.
        async fn start_live() -> Self {
            Self::start_live_with(false).await
        }

        async fn start_live_with(block_close: bool) -> Self {
            let mut h = Self::start_with(block_close);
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

        /// Queues a frame without waiting for its reply.
        async fn queue(&self, frame_type: &str, payload: Value) -> Uuid {
            let request_id = Uuid::now_v7();
            self.send_json(json!({
                "version": 1,
                "type": frame_type,
                "request_id": request_id,
                "payload": payload
            }))
            .await;
            request_id
        }

        async fn queue_message(&self) -> Uuid {
            let payload = json!({
                "client_message_id": Uuid::now_v7(),
                "conversation_id": Uuid::from_u128(10),
                "content_type": "text/plain",
                "body": "hello"
            });
            self.queue("message.send", payload).await
        }

        /// The reply to `request_id` must be the next frame.
        async fn expect_reply(&mut self, request_id: Uuid, reply_type: &str) {
            let reply = self.recv_json().await;
            assert_eq!(reply["type"], reply_type, "unexpected frame: {reply}");
            assert_eq!(reply["request_id"], request_id.to_string());
        }

        async fn send_message(&mut self) {
            let request_id = self.queue_message().await;
            self.expect_reply(request_id, "message.accepted").await;
        }

        async fn expect_silence_except_heartbeats(&mut self, time: Duration) {
            let end = tokio::time::Instant::now() + time;
            while let Ok(frame) = tokio::time::timeout_at(end, self.out_rx.recv()).await {
                assert!(matches!(frame, Some(WsFrame::Ping(_))), "{frame:?}");
            }
        }

        /// Paused time passes only when every task is idle, so nothing more is about to be sent.
        async fn expect_silence(&mut self) {
            let frame = tokio::time::timeout(Duration::from_millis(1), self.out_rx.recv()).await;
            assert!(frame.is_err(), "unexpected frame: {frame:?}");
        }

        /// Commits and wakes `seq` as a marker: it must be the next frame, after one page query.
        async fn expect_only_marker(&mut self, seq: u64) {
            let calls = self.sync.page_calls();
            self.commit_events(seq..=seq);
            self.wake(seq).await;
            self.expect_events(seq..=seq).await;
            self.send_message().await;
            assert_eq!(self.sync.page_calls(), calls + 1);
        }
    }

    #[tokio::test(start_paused = true)]
    async fn safety_poll_idle_event_does_not_extend_deadline() {
        let mut h = Harness::start_live().await;
        let mut gate = h.sync.gate_pages();
        h.commit_events(1..=1);
        let before = h.sync.page_calls();
        tokio::time::advance(Duration::from_secs(15)).await;
        assert_eq!(gate.entered.recv().await, Some(EventSeq(0)));
        assert_eq!(h.sync.page_calls(), before + 1);
        assert!(h.out_rx.try_recv().is_err());
        h.sync.open_gate(&gate);
        for _ in 0..20 {
            tokio::task::yield_now().await;
        }
        let WsFrame::Text(event) = h.out_rx.try_recv().unwrap() else {
            panic!("expected poll event")
        };
        let event: Value = serde_json::from_str(&event).unwrap();
        assert_eq!(event["type"], "event");
        assert_eq!(event["payload"]["event_seq"], 1);
        h.wake(1).await;
        tokio::task::yield_now().await;
        assert!(h.out_rx.try_recv().is_err());
        tokio::time::advance(Duration::from_secs(44)).await;
        for _ in 0..20 {
            tokio::task::yield_now().await;
        }
        while let Ok(frame) = h.out_rx.try_recv() {
            assert!(matches!(frame, WsFrame::Ping(_)), "{frame:?}");
        }
        assert!(!h.registry.is_empty());
        tokio::time::advance(Duration::from_secs(1)).await;
        for _ in 0..20 {
            tokio::task::yield_now().await;
        }
        let mut closed = false;
        while let Ok(frame) = h.out_rx.try_recv() {
            match frame {
                WsFrame::Ping(_) => {}
                WsFrame::Close(Some(1000)) => closed = true,
                other => panic!("unexpected frame: {other:?}"),
            }
        }
        assert!(closed, "silent connection must close at the idle deadline");
        h.shutdown().await;
    }

    #[derive(Default)]
    struct PollCounts(Mutex<Vec<SafetyPollOutcome>>);

    impl SafetyPollMetrics for PollCounts {
        fn record_poll(&self, outcome: SafetyPollOutcome) {
            self.0.lock().unwrap().push(outcome);
        }
    }

    #[tokio::test(start_paused = true)]
    async fn safety_poll_metrics_multi_page_and_stale_wake() {
        let mut h = Harness::start_live().await;
        h.sync.state.lock().unwrap().page_size = 1;
        h.commit_events(1..=2);
        let mut gate = h.sync.gate_pages();
        tokio::time::advance(Duration::from_secs(7)).await;
        assert_eq!(gate.entered.recv().await, Some(EventSeq(0)));
        assert!(h.poll_metrics.0.lock().unwrap().is_empty());
        gate.release_one();
        assert_eq!(gate.entered.recv().await, Some(EventSeq(1)));
        assert!(h.poll_metrics.0.lock().unwrap().is_empty());
        gate.release_one();
        for _ in 0..20 {
            tokio::task::yield_now().await;
        }
        assert_eq!(
            *h.poll_metrics.0.lock().unwrap(),
            vec![SafetyPollOutcome::Behind]
        );
        assert_eq!(h.sync.page_calls(), 3);
        for seq in 1..=2 {
            let WsFrame::Text(text) = h.out_rx.try_recv().unwrap() else {
                panic!("expected poll event")
            };
            let event: Value = serde_json::from_str(&text).unwrap();
            assert_eq!(event["type"], "event");
            assert_eq!(event["payload"]["event_seq"], seq);
        }
        assert!(h.out_rx.try_recv().is_err());
        h.wake(2).await;
        let marker = h.queue_message().await;
        for _ in 0..20 {
            tokio::task::yield_now().await;
        }
        let WsFrame::Text(text) = h.out_rx.try_recv().unwrap() else {
            panic!("expected marker")
        };
        let reply: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(reply["type"], "message.accepted");
        assert_eq!(reply["request_id"], marker.to_string());
        assert!(h.out_rx.try_recv().is_err());
        assert!(gate.entered.try_recv().is_err());
        assert_eq!(h.sync.page_calls(), 3);
        assert_eq!(
            *h.poll_metrics.0.lock().unwrap(),
            vec![SafetyPollOutcome::Behind]
        );
        h.shutdown().await;
    }

    #[tokio::test(start_paused = true)]
    async fn safety_poll_metrics_one_outcome_per_completed_poll() {
        let identity = ConnectionIdentity {
            user_id: UserId(Uuid::from_u128(1)),
            device_id: DeviceId(Uuid::from_u128(2)),
            session_id: SessionId(Uuid::from_u128(3)),
            family: None,
        };
        let sync = Arc::new(FakeSync::default());
        sync.state.lock().unwrap().page_size = 1;
        let metrics = Arc::new(PollCounts::default());
        let (handle, mut frames) = ConnectionHandle::channel(0);
        let mut handler = WsHandler::new(
            identity,
            Arc::new(FakeMessaging::default()),
            Arc::clone(&sync),
            Arc::new(FakeReceipts::default()),
            Arc::new(InProcessWakeBus::default()),
            SendLimiter::default(),
            handle,
        )
        .with_poll_metrics(metrics.clone());
        handler.safety_poll(true).await.unwrap();
        assert!(
            handler
                .handle_sync_hello(None, json!({"cursor": 0}))
                .await
                .unwrap()
                .is_none()
        );
        assert!(matches!(frames.try_recv(), Ok(WsFrame::Text(_))));
        handler.safety_poll(true).await.unwrap();
        assert_eq!(
            *metrics.0.lock().unwrap(),
            vec![SafetyPollOutcome::NoPosition, SafetyPollOutcome::Current]
        );
        sync.push_event(msg_event(identity.user_id, 1, 10, 101, 1));
        sync.push_event(msg_event(identity.user_id, 2, 10, 102, 2));
        let mut gate = sync.gate_pages();
        let (page, ()) = tokio::join!(handler.safety_poll(true), async {
            assert_eq!(gate.entered.recv().await, Some(EventSeq(0)));
            gate.release_one();
        });
        page.unwrap();
        assert!(handler.poll_pending());
        assert_eq!(metrics.0.lock().unwrap().len(), 2);
        let (page, ()) = tokio::join!(handler.safety_poll(false), async {
            assert_eq!(gate.entered.recv().await, Some(EventSeq(1)));
            sync.open_gate(&gate);
        });
        page.unwrap();
        assert_eq!(
            *metrics.0.lock().unwrap(),
            vec![
                SafetyPollOutcome::NoPosition,
                SafetyPollOutcome::Current,
                SafetyPollOutcome::Behind
            ]
        );
        for seq in 1..=2 {
            let WsFrame::Text(text) = frames.try_recv().unwrap() else {
                panic!("expected event")
            };
            assert_eq!(
                serde_json::from_str::<Value>(&text).unwrap()["payload"]["event_seq"],
                seq
            );
        }
        sync.state.lock().unwrap().next_error = Some(SyncError::Storage(StorageError));
        handler.safety_poll(true).await.unwrap();
        handler.poll_position = Some(EventSeq(3));
        handler.safety_poll(true).await.unwrap();
        assert!(matches!(frames.try_recv(), Ok(WsFrame::Text(_))));
        assert!(frames.try_recv().is_err());
        assert_eq!(
            *metrics.0.lock().unwrap(),
            vec![
                SafetyPollOutcome::NoPosition,
                SafetyPollOutcome::Current,
                SafetyPollOutcome::Behind,
                SafetyPollOutcome::Error,
                SafetyPollOutcome::Reset
            ]
        );
    }

    #[tokio::test(start_paused = true)]
    async fn safety_poll_close_between_pages_cancels_without_outcome() {
        let mut h = Harness::start_live().await;
        h.sync.state.lock().unwrap().page_size = 1;
        let mut gate = h.sync.gate_pages();
        h.commit_events(1..=3);
        tokio::time::advance(Duration::from_secs(7)).await;
        assert_eq!(gate.entered.recv().await, Some(EventSeq(0)));
        assert_eq!(h.sync.page_calls(), 2);
        assert!(h.poll_metrics.0.lock().unwrap().is_empty());
        h.in_tx.send(Ok(WsFrame::Close(Some(1000)))).await.unwrap();
        gate.release_one();
        h.tasks.join_next().await.unwrap().unwrap().unwrap();
        assert_eq!(h.sync.page_calls(), 2);
        assert!(gate.entered.try_recv().is_err());
        assert!(h.poll_metrics.0.lock().unwrap().is_empty());
        let mut closed = false;
        while let Ok(frame) = h.out_rx.try_recv() {
            match frame {
                WsFrame::Close(Some(1000)) => closed = true,
                WsFrame::Text(text) => {
                    let event: Value = serde_json::from_str(&text).unwrap();
                    assert_eq!(event["type"], "event");
                    assert_eq!(event["payload"]["event_seq"], 1);
                }
                other => panic!("unexpected frame: {other:?}"),
            }
        }
        assert!(closed);
        assert!(h.registry.is_empty());
    }

    #[tokio::test(start_paused = true)]
    async fn safety_poll_cadence_phase_spreads_full_device_ids() {
        let base = 0x01900000000070008000000000000000_u128;
        let interval = 15_000_000_000_u128;
        let identity = ConnectionIdentity {
            user_id: UserId(Uuid::from_u128(1)),
            device_id: DeviceId(Uuid::from_u128(base)),
            session_id: SessionId(Uuid::from_u128(3)),
            family: None,
        };
        let (handle, _frames) = ConnectionHandle::channel(0);
        let mut handler = WsHandler::new(
            identity,
            Arc::new(FakeMessaging::default()),
            Arc::new(FakeSync::default()),
            Arc::new(FakeReceipts::default()),
            Arc::new(InProcessWakeBus::default()),
            SendLimiter::default(),
            handle,
        );
        for expected in [0_u128, 5_000_000_000, 10_000_000_000, 14_999_999_999] {
            let id = base + (expected + interval - base % interval) % interval;
            assert_eq!(id >> 80, base >> 80);
            handler.identity.device_id = DeviceId(Uuid::from_u128(id));
            let phase = handler.poll_phase();
            assert_eq!(phase, Duration::from_nanos(expected as u64));
            handler.identity.device_id = DeviceId(Uuid::from_u128(id));
            assert_eq!(handler.poll_phase(), phase);
            assert!(phase < Duration::from_secs(15));
        }
        handler.identity.device_id = DeviceId(Uuid::from_u128(base));
        let phase = handler.poll_phase();
        handler.identity.device_id = DeviceId(Uuid::from_u128(base ^ (1_u128 << 80)));
        assert_ne!(handler.poll_phase(), phase);
    }

    #[tokio::test(start_paused = true)]
    async fn safety_poll_hello_between_waiting_frame_interleaving() {
        for case in ["reset", "successful_hello", "failed_hello", "ack", "read"] {
            let mut h = Harness::start_live().await;
            let mut gate = h.sync.gate_pages();
            h.commit_events(1..=1);
            h.wake(1).await;
            assert_eq!(gate.entered.recv().await, Some(EventSeq(0)));
            assert_eq!(h.sync.page_calls(), 2);
            tokio::time::advance(Duration::from_secs(8)).await;
            if case == "reset" {
                h.receipts
                    .push_ack_result(Err(ReceiptsError::ResetRequired { head: EventSeq(1) }));
            }
            if case == "failed_hello" {
                h.sync.state.lock().unwrap().fail_pages = true;
            }
            let first = if case == "read" {
                h.queue(
                    "conversation.read",
                    json!({"conversation_id": Uuid::from_u128(10), "last_read_sequence": 1}),
                )
                .await
            } else if case == "ack" || case == "reset" {
                h.queue("sync.ack", json!({"cursor": 1})).await
            } else {
                h.queue("sync.hello", json!({"cursor": 1})).await
            };
            let second = h.queue_message().await;
            assert!(h.out_rx.try_recv().is_err());
            gate.release_one();
            for _ in 0..20 {
                tokio::task::yield_now().await;
            }
            if case.ends_with("hello") {
                assert_eq!(gate.entered.try_recv().unwrap(), EventSeq(1));
                assert_eq!(h.sync.page_calls(), 3);
                gate.release_one();
                for _ in 0..20 {
                    tokio::task::yield_now().await;
                }
            }
            if case == "successful_hello" || case == "ack" || case == "read" {
                assert_eq!(gate.entered.try_recv().unwrap(), EventSeq(1));
                let expected_calls = if case == "successful_hello" { 4 } else { 3 };
                assert_eq!(h.sync.page_calls(), expected_calls);
                assert_eq!(h.messaging.state.lock().unwrap().calls, 0);
                gate.release_one();
                for _ in 0..20 {
                    tokio::task::yield_now().await;
                }
            } else {
                assert!(gate.entered.try_recv().is_err());
                assert_eq!(h.sync.page_calls(), if case == "reset" { 2 } else { 3 });
            }
            let mut output = Vec::new();
            while let Ok(frame) = h.out_rx.try_recv() {
                if let WsFrame::Text(text) = frame {
                    output.push(serde_json::from_str::<Value>(&text).unwrap());
                }
            }
            assert_eq!(output[0]["type"], "event");
            assert_eq!(output[0]["payload"]["event_seq"], 1);
            if case != "ack" && case != "read" {
                assert_eq!(output[1]["request_id"], first.to_string());
                assert_eq!(
                    output[1]["type"],
                    match case {
                        "reset" => "sync.reset_required",
                        "successful_hello" => "sync.caught_up",
                        _ => "error",
                    }
                );
            }
            let last = output.last().unwrap();
            assert_eq!(last["type"], "message.accepted");
            assert_eq!(last["request_id"], second.to_string());
            assert_eq!(
                output.len(),
                if case == "ack" || case == "read" {
                    2
                } else {
                    3
                }
            );
            h.shutdown().await;
        }
    }

    #[tokio::test(start_paused = true)]
    async fn safety_poll_hello_between_pages_cancels_old_poll() {
        for fails in [true, false] {
            let mut h = Harness::start_live().await;
            h.sync.state.lock().unwrap().page_size = 1;
            let mut gate = h.sync.gate_pages();
            h.commit_events(1..=3);
            tokio::time::advance(Duration::from_secs(7)).await;
            assert_eq!(gate.entered.recv().await, Some(EventSeq(0)));
            assert_eq!(h.sync.page_calls(), 2);
            assert!(h.out_rx.try_recv().is_err());
            let hello = h.queue("sync.hello", json!({"cursor": 1})).await;
            if fails {
                h.sync.state.lock().unwrap().fail_pages = true;
            }
            gate.release_one();
            assert_eq!(gate.entered.recv().await, Some(EventSeq(1)));
            assert_eq!(h.sync.page_calls(), 3);
            if fails {
                h.sync.state.lock().unwrap().fail_pages = false;
                h.sync.open_gate(&gate);
            } else {
                gate.release_one();
                assert_eq!(gate.entered.recv().await, Some(EventSeq(2)));
                assert_eq!(h.sync.page_calls(), 4);
                h.sync.open_gate(&gate);
            }
            for _ in 0..20 {
                tokio::task::yield_now().await;
            }
            let mut output = Vec::new();
            while let Ok(frame) = h.out_rx.try_recv() {
                match frame {
                    WsFrame::Text(text) => {
                        output.push(serde_json::from_str::<Value>(&text).unwrap())
                    }
                    other => panic!("unexpected frame: {other:?}"),
                }
            }
            assert_eq!(output[0]["type"], "event");
            assert_eq!(output[0]["payload"]["event_seq"], 1);
            if fails {
                assert_eq!(output.len(), 2);
                assert_eq!(output[1]["type"], "error");
                assert_eq!(output[1]["payload"]["code"], "internal");
                assert_eq!(output[1]["request_id"], hello.to_string());
                assert_eq!(h.sync.page_calls(), 3);
            } else {
                assert_eq!(output.len(), 4);
                assert_eq!(output[1]["type"], "event");
                assert_eq!(output[1]["payload"]["event_seq"], 2);
                assert_eq!(output[2]["type"], "event");
                assert_eq!(output[2]["payload"]["event_seq"], 3);
                assert_eq!(output[3]["type"], "sync.caught_up");
                assert_eq!(output[3]["payload"]["head"], 3);
                assert_eq!(output[3]["request_id"], hello.to_string());
                assert_eq!(h.sync.page_calls(), 4);
            }
            h.shutdown().await;
        }
    }

    #[tokio::test(start_paused = true)]
    async fn safety_poll_waiting_frame_real_handler_positions() {
        let identity = ConnectionIdentity {
            user_id: UserId(Uuid::from_u128(1)),
            device_id: DeviceId(Uuid::from_u128(2)),
            session_id: SessionId(Uuid::from_u128(3)),
            family: None,
        };
        let sync = Arc::new(FakeSync::default());
        let receipts = Arc::new(FakeReceipts::default());
        let (handle, mut frames) = ConnectionHandle::channel(0);
        let mut handler = WsHandler::new(
            identity,
            Arc::new(FakeMessaging::default()),
            Arc::clone(&sync),
            Arc::clone(&receipts),
            Arc::new(InProcessWakeBus::default()),
            SendLimiter::default(),
            handle,
        );
        sync.push_event(msg_event(identity.user_id, 1, 10, 101, 1));
        handler
            .handle_sync_hello(None, json!({"cursor": 1}))
            .await
            .unwrap();
        assert!(matches!(frames.try_recv(), Ok(WsFrame::Text(_))));
        assert_eq!(handler.poll_position, Some(EventSeq(1)));

        handler
            .handle_sync_ack(None, json!({"cursor": 1}))
            .await
            .unwrap();
        assert_eq!(handler.poll_position, Some(EventSeq(1)));
        let calls = sync.page_calls();
        handler.safety_poll(true).await.unwrap();
        assert_eq!(sync.page_calls(), calls + 1);
        assert_eq!(handler.poll_position, Some(EventSeq(1)));
        assert!(frames.try_recv().is_err());

        receipts.push_ack_result(Err(ReceiptsError::ResetRequired { head: EventSeq(1) }));
        let reset = handler
            .handle_sync_ack(None, json!({"cursor": 1}))
            .await
            .unwrap();
        assert!(matches!(reset, Some(WsFrame::Text(_))));
        assert_eq!(handler.poll_position, None);
        let calls = sync.page_calls();
        handler.safety_poll(true).await.unwrap();
        assert_eq!(sync.page_calls(), calls);
        assert!(frames.try_recv().is_err());

        handler
            .handle_sync_hello(None, json!({"cursor": 1}))
            .await
            .unwrap();
        assert!(matches!(frames.try_recv(), Ok(WsFrame::Text(_))));
        assert_eq!(handler.poll_position, Some(EventSeq(1)));
        sync.state.lock().unwrap().fail_pages = true;
        assert!(matches!(
            handler
                .handle_sync_hello(None, json!({"cursor": 1}))
                .await
                .unwrap(),
            Some(WsFrame::Text(_))
        ));
        assert_eq!(handler.poll_position, None);
        let calls = sync.page_calls();
        handler.safety_poll(true).await.unwrap();
        assert_eq!(sync.page_calls(), calls);
        assert!(frames.try_recv().is_err());
        sync.state.lock().unwrap().fail_pages = false;
        handler
            .handle_sync_hello(None, json!({"cursor": 1}))
            .await
            .unwrap();
        assert!(matches!(frames.try_recv(), Ok(WsFrame::Text(_))));
        let calls = sync.page_calls();
        handler.safety_poll(true).await.unwrap();
        assert_eq!(sync.page_calls(), calls + 1);
        assert_eq!(handler.poll_position, Some(EventSeq(1)));
        assert!(frames.try_recv().is_err());
    }

    #[tokio::test(start_paused = true)]
    async fn safety_poll_storage_error_outcomes_and_recovery() {
        let identity = ConnectionIdentity {
            user_id: UserId(Uuid::from_u128(1)),
            device_id: DeviceId(Uuid::from_u128(2)),
            session_id: SessionId(Uuid::from_u128(3)),
            family: None,
        };
        let sync = Arc::new(FakeSync::default());
        let metrics = Arc::new(PollCounts::default());
        let (handle, mut frames) = ConnectionHandle::channel(0);
        let mut handler = WsHandler::new(
            identity,
            Arc::new(FakeMessaging::default()),
            Arc::clone(&sync),
            Arc::new(FakeReceipts::default()),
            Arc::new(InProcessWakeBus::default()),
            SendLimiter::default(),
            handle,
        )
        .with_poll_metrics(metrics.clone());

        handler.safety_poll(true).await.unwrap();
        assert_eq!(sync.page_calls(), 0);
        assert!(frames.try_recv().is_err());
        assert_eq!(handler.poll_position, None);

        assert!(
            handler
                .handle_sync_hello(None, json!({"cursor": 0}))
                .await
                .unwrap()
                .is_none()
        );
        assert_eq!(handler.poll_position, Some(EventSeq(0)));
        let WsFrame::Text(caught_up) = frames.try_recv().unwrap() else {
            panic!("expected caught_up")
        };
        assert_eq!(
            serde_json::from_str::<Value>(&caught_up).unwrap()["type"],
            "sync.caught_up"
        );
        let mut gate = sync.gate_pages();
        let (poll, ()) = tokio::join!(handler.safety_poll(true), async {
            assert_eq!(gate.entered.recv().await, Some(EventSeq(0)));
            sync.open_gate(&gate);
        });
        poll.unwrap();
        assert_eq!(sync.page_calls(), 2);
        assert!(frames.try_recv().is_err());

        sync.push_event(msg_event(identity.user_id, 1, 10, 101, 1));
        let mut gate = sync.gate_pages();
        let (poll, ()) = tokio::join!(handler.safety_poll(true), async {
            assert_eq!(gate.entered.recv().await, Some(EventSeq(0)));
            sync.open_gate(&gate);
        });
        poll.unwrap();
        assert_eq!(handler.poll_position, Some(EventSeq(1)));
        let WsFrame::Text(event) = frames.try_recv().unwrap() else {
            panic!("expected event")
        };
        assert_eq!(
            serde_json::from_str::<Value>(&event).unwrap()["payload"]["event_seq"],
            1
        );
        sync.state.lock().unwrap().fail_pages = true;
        handler.safety_poll(true).await.unwrap();
        assert_eq!(handler.poll_position, Some(EventSeq(1)));
        assert!(handler.wake_rx.is_some());
        assert!(frames.try_recv().is_err());
        sync.state.lock().unwrap().fail_pages = false;
        handler.safety_poll(true).await.unwrap();
        assert_eq!(sync.page_calls(), 5);
        assert_eq!(
            *metrics.0.lock().unwrap(),
            vec![
                SafetyPollOutcome::NoPosition,
                SafetyPollOutcome::Current,
                SafetyPollOutcome::Behind,
                SafetyPollOutcome::Error,
                SafetyPollOutcome::Current
            ]
        );

        sync.state.lock().unwrap().fail_pages = true;
        let reply = handler
            .handle_sync_hello(None, json!({"cursor": 1}))
            .await
            .unwrap();
        assert!(matches!(reply, Some(WsFrame::Text(_))));
        assert_eq!(handler.poll_position, None);
        let calls = sync.page_calls();
        handler.safety_poll(true).await.unwrap();
        assert_eq!(sync.page_calls(), calls);
        assert!(frames.try_recv().is_err());

        sync.state.lock().unwrap().fail_pages = false;
        assert!(
            handler
                .handle_sync_hello(None, json!({"cursor": 1}))
                .await
                .unwrap()
                .is_none()
        );
        assert_eq!(handler.poll_position, Some(EventSeq(1)));
        assert!(matches!(frames.try_recv(), Ok(WsFrame::Text(_))));
        handler.poll_position = Some(EventSeq(2));
        handler.safety_poll(true).await.unwrap();
        assert_eq!(handler.poll_position, None);
        let WsFrame::Text(reset) = frames.try_recv().unwrap() else {
            panic!("expected reset")
        };
        let reset: Value = serde_json::from_str(&reset).unwrap();
        assert_eq!(reset["type"], "sync.reset_required");
        assert_eq!(reset["payload"]["head"], 1);
        let calls = sync.page_calls();
        handler.safety_poll(true).await.unwrap();
        assert_eq!(sync.page_calls(), calls);
        assert!(frames.try_recv().is_err());
        assert_eq!(
            &metrics.0.lock().unwrap()[5..],
            &[
                SafetyPollOutcome::NoPosition,
                SafetyPollOutcome::Reset,
                SafetyPollOutcome::NoPosition
            ]
        );

        assert!(
            handler
                .handle_sync_hello(None, json!({"cursor": 1}))
                .await
                .unwrap()
                .is_none()
        );
        assert!(matches!(frames.try_recv(), Ok(WsFrame::Text(_))));
        sync.state.lock().unwrap().page_size = 1;
        sync.push_event(msg_event(identity.user_id, 2, 10, 102, 2));
        sync.push_event(msg_event(identity.user_id, 3, 10, 103, 3));
        let calls = sync.page_calls();
        let outcomes = metrics.0.lock().unwrap().len();
        handler.safety_poll(true).await.unwrap();
        assert_eq!(sync.page_calls(), calls + 1);
        assert!(handler.poll_pending());
        assert_eq!(handler.poll_position, Some(EventSeq(2)));
        let WsFrame::Text(event) = frames.try_recv().unwrap() else {
            panic!("expected first page")
        };
        assert_eq!(
            serde_json::from_str::<Value>(&event).unwrap()["payload"]["event_seq"],
            2
        );
        assert_eq!(metrics.0.lock().unwrap().len(), outcomes);
        sync.state.lock().unwrap().fail_pages = true;
        handler.safety_poll(false).await.unwrap();
        assert_eq!(sync.page_calls(), calls + 2);
        assert_eq!(handler.poll_position, Some(EventSeq(2)));
        assert!(!handler.poll_pending());
        assert!(handler.wake_rx.is_some());
        assert!(frames.try_recv().is_err());
        assert_eq!(
            &metrics.0.lock().unwrap()[outcomes..],
            &[SafetyPollOutcome::Error]
        );
        sync.state.lock().unwrap().fail_pages = false;
        handler.safety_poll(true).await.unwrap();
        assert_eq!(sync.page_calls(), calls + 3);
        assert_eq!(handler.poll_position, Some(EventSeq(3)));
        let WsFrame::Text(event) = frames.try_recv().unwrap() else {
            panic!("expected recovery")
        };
        assert_eq!(
            serde_json::from_str::<Value>(&event).unwrap()["payload"]["event_seq"],
            3
        );
        assert_eq!(
            &metrics.0.lock().unwrap()[outcomes..],
            &[SafetyPollOutcome::Error, SafetyPollOutcome::Behind]
        );
        assert!(frames.try_recv().is_err());

        sync.state.lock().unwrap().next_error = Some(SyncError::CounterBehindEvent);
        let calls = sync.page_calls();
        handler.safety_poll(true).await.unwrap();
        assert_eq!(sync.page_calls(), calls + 1);
        assert_eq!(handler.poll_position, Some(EventSeq(3)));
        let WsFrame::Text(error) = frames.try_recv().unwrap() else {
            panic!("expected invariant error")
        };
        let error: Value = serde_json::from_str(&error).unwrap();
        assert_eq!(error["type"], "error");
        assert_eq!(error["payload"]["code"], "internal");
        assert_eq!(
            metrics.0.lock().unwrap().last(),
            Some(&SafetyPollOutcome::Error)
        );

        sync.push_event(msg_event(identity.user_id, 4, 10, 104, 4));
        {
            let mut state = sync.state.lock().unwrap();
            state.head = 1003;
            state.reset_if_after_above_or_lag = Some(1000);
        }
        handler.safety_poll(true).await.unwrap();
        assert_eq!(handler.poll_position, Some(EventSeq(4)));
        assert!(handler.poll_pending());
        let WsFrame::Text(event) = frames.try_recv().unwrap() else {
            panic!("expected threshold event")
        };
        assert_eq!(
            serde_json::from_str::<Value>(&event).unwrap()["payload"]["event_seq"],
            4
        );
        sync.state.lock().unwrap().head = 1005;
        handler.safety_poll(false).await.unwrap();
        assert_eq!(handler.poll_position, None);
        let WsFrame::Text(reset) = frames.try_recv().unwrap() else {
            panic!("expected threshold reset")
        };
        let reset: Value = serde_json::from_str(&reset).unwrap();
        assert_eq!(reset["type"], "sync.reset_required");
        assert_eq!(reset["payload"]["head"], 1005);
        assert_eq!(
            metrics.0.lock().unwrap().last(),
            Some(&SafetyPollOutcome::Reset)
        );

        handler.identity.device_id = DeviceId(Uuid::from_u128(0x01900000000070008000000000000000));
        let first_phase = handler.poll_phase();
        handler.identity.device_id = DeviceId(Uuid::from_u128(0x0190000000007000800000037e11d5ff));
        let later_phase = handler.poll_phase();
        assert_ne!(first_phase, later_phase);
        assert!(first_phase < Duration::from_secs(15));
        assert!(later_phase < Duration::from_secs(15));
    }

    #[tokio::test(start_paused = true)]
    async fn safety_poll_storage_error_retries_on_next_tick_and_keeps_wake() {
        for fail_first in [true, false] {
            let mut h = Harness::start_live().await;
            h.sync.state.lock().unwrap().page_size = 1;
            h.commit_events(1..=2);
            let mut gate = h.sync.gate_pages();
            h.sync.state.lock().unwrap().fail_pages = fail_first;
            tokio::time::advance(Duration::from_secs(7)).await;
            assert_eq!(gate.entered.recv().await, Some(EventSeq(0)));
            assert_eq!(h.sync.page_calls(), 2);
            assert!(h.out_rx.try_recv().is_err());
            if !fail_first {
                h.sync.state.lock().unwrap().fail_pages = true;
                gate.release_one();
                assert_eq!(gate.entered.recv().await, Some(EventSeq(1)));
                assert_eq!(h.sync.page_calls(), 3);
            }
            h.sync.state.lock().unwrap().fail_pages = false;
            gate.release_one();
            for _ in 0..20 {
                tokio::task::yield_now().await;
            }
            assert_eq!(
                *h.poll_metrics.0.lock().unwrap(),
                vec![SafetyPollOutcome::Error]
            );
            let calls_after_error = if fail_first { 2 } else { 3 };
            assert_eq!(h.sync.page_calls(), calls_after_error);
            assert!(gate.entered.try_recv().is_err());
            if !fail_first {
                let WsFrame::Text(text) = h.out_rx.try_recv().unwrap() else {
                    panic!("expected first event")
                };
                let event: Value = serde_json::from_str(&text).unwrap();
                assert_eq!(event["type"], "event");
                assert_eq!(event["payload"]["event_seq"], 1);
            }
            assert!(h.out_rx.try_recv().is_err());

            tokio::time::advance(Duration::from_secs(15)).await;
            assert_eq!(
                gate.entered.recv().await,
                Some(EventSeq(if fail_first { 0 } else { 1 }))
            );
            gate.release_one();
            if fail_first {
                assert_eq!(gate.entered.recv().await, Some(EventSeq(1)));
                gate.release_one();
            }
            for _ in 0..20 {
                tokio::task::yield_now().await;
            }
            let recovered: Vec<u64> = std::iter::from_fn(|| h.out_rx.try_recv().ok())
                .filter_map(|frame| {
                    let text = match frame {
                        WsFrame::Ping(_) => return None,
                        WsFrame::Text(text) => text,
                        other => panic!("unexpected frame: {other:?}"),
                    };
                    let event: Value = serde_json::from_str(&text).unwrap();
                    assert_eq!(event["type"], "event");
                    Some(event["payload"]["event_seq"].as_u64().unwrap())
                })
                .collect();
            assert_eq!(recovered, if fail_first { vec![1, 2] } else { vec![2] });
            assert_eq!(
                *h.poll_metrics.0.lock().unwrap(),
                vec![SafetyPollOutcome::Error, SafetyPollOutcome::Behind]
            );
            assert!(gate.entered.try_recv().is_err());

            h.commit_events(3..=3);
            h.wake(3).await;
            assert_eq!(gate.entered.recv().await, Some(EventSeq(2)));
            gate.release_one();
            for _ in 0..20 {
                tokio::task::yield_now().await;
            }
            let WsFrame::Text(text) = h.out_rx.try_recv().unwrap() else {
                panic!("expected wake event")
            };
            let event: Value = serde_json::from_str(&text).unwrap();
            assert_eq!(event["type"], "event");
            assert_eq!(event["payload"]["event_seq"], 3);
            assert!(h.out_rx.try_recv().is_err());
            assert_eq!(
                *h.poll_metrics.0.lock().unwrap(),
                vec![SafetyPollOutcome::Error, SafetyPollOutcome::Behind]
            );
            h.shutdown().await;
        }
    }

    struct GatedRealSync {
        service: SyncService<NoUow, BadEventLog>,
        entered: mpsc::Sender<EventSeq>,
        gate: Arc<Semaphore>,
    }

    impl EventSyncer for GatedRealSync {
        async fn page(
            &self,
            user: UserId,
            after: EventSeq,
            limit: usize,
        ) -> Result<EventPage, SyncError> {
            self.entered.send(after).await.unwrap();
            self.gate.acquire().await.unwrap().forget();
            self.service.page(user, after, limit).await
        }
    }

    #[tokio::test(start_paused = true)]
    async fn safety_poll_compare_unrepresentable_row_uses_reread_head() {
        for (second_head, expected_type, expected_head) in
            [(5, "sync.reset_required", Some(5)), (0, "error", None)]
        {
            let identity = ConnectionIdentity {
                user_id: UserId(Uuid::from_u128(1)),
                device_id: DeviceId(Uuid::from_u128(2)),
                session_id: SessionId(Uuid::from_u128(3)),
                family: None,
            };
            let (entered, mut page_calls) = mpsc::channel(4);
            let gate = Arc::new(Semaphore::new(0));
            let sync = Arc::new(GatedRealSync {
                service: SyncService::new(
                    NoUow,
                    BadEventLog {
                        bad_seq: 1,
                        heads: Mutex::new(VecDeque::from([0, 1, second_head])),
                    },
                ),
                entered,
                gate: Arc::clone(&gate),
            });
            let metrics = Arc::new(PollCounts::default());
            let (handle, mut frames) = ConnectionHandle::channel(0);
            let mut handler = WsHandler::new(
                identity,
                Arc::new(FakeMessaging::default()),
                sync,
                Arc::new(FakeReceipts::default()),
                Arc::new(InProcessWakeBus::default()),
                SendLimiter::default(),
                handle,
            )
            .with_poll_metrics(metrics.clone());
            let (hello, ()) = tokio::join!(
                handler.handle_sync_hello(None, json!({"cursor": 0})),
                async {
                    assert_eq!(page_calls.recv().await, Some(EventSeq(0)));
                    gate.add_permits(1);
                }
            );
            assert!(hello.unwrap().is_none());
            let WsFrame::Text(caught_up) = frames.try_recv().unwrap() else {
                panic!("expected caught_up")
            };
            assert_eq!(
                serde_json::from_str::<Value>(&caught_up).unwrap()["payload"]["head"],
                0
            );
            assert_eq!(handler.poll_position, Some(EventSeq(0)));
            let (poll, ()) = tokio::join!(handler.safety_poll(true), async {
                assert_eq!(page_calls.recv().await, Some(EventSeq(0)));
                gate.add_permits(1);
            });
            poll.unwrap();
            let WsFrame::Text(frame) = frames.try_recv().unwrap() else {
                panic!("expected reset or error")
            };
            let frame: Value = serde_json::from_str(&frame).unwrap();
            assert_eq!(frame["type"], expected_type);
            if let Some(head) = expected_head {
                assert_eq!(frame["payload"]["head"], head);
                assert_eq!(handler.poll_position, None);
                assert_eq!(*metrics.0.lock().unwrap(), vec![SafetyPollOutcome::Reset]);
            } else {
                assert_eq!(frame["payload"]["code"], "internal");
                assert_eq!(handler.poll_position, Some(EventSeq(0)));
                assert_eq!(*metrics.0.lock().unwrap(), vec![SafetyPollOutcome::Error]);
            }
            assert!(frames.try_recv().is_err());
            assert!(page_calls.try_recv().is_err());
        }
    }

    #[tokio::test(start_paused = true)]
    async fn safety_poll_no_position_partial_hello_failure_and_wake() {
        let identity = ConnectionIdentity {
            user_id: UserId(Uuid::from_u128(1)),
            device_id: DeviceId(Uuid::from_u128(2)),
            session_id: SessionId(Uuid::from_u128(3)),
            family: None,
        };
        let sync = Arc::new(FakeSync::default());
        sync.state.lock().unwrap().page_size = 1;
        sync.push_event(msg_event(identity.user_id, 1, 10, 101, 1));
        sync.push_event(msg_event(identity.user_id, 2, 10, 102, 2));
        let bus = Arc::new(InProcessWakeBus::default());
        let receipts = Arc::new(FakeReceipts::default());
        let (handle, mut frames) = ConnectionHandle::channel(0);
        let mut handler = WsHandler::new(
            identity,
            Arc::new(FakeMessaging::default()),
            Arc::clone(&sync),
            Arc::clone(&receipts),
            Arc::clone(&bus),
            SendLimiter::default(),
            handle,
        );
        let mut gate = sync.gate_pages();
        let task = tokio::spawn(async move {
            let result = handler.handle_sync_hello(None, json!({"cursor": 0})).await;
            (handler, result)
        });
        assert_eq!(gate.entered.recv().await, Some(EventSeq(0)));
        assert_eq!(sync.page_calls(), 1);
        assert!(frames.try_recv().is_err());
        sync.state.lock().unwrap().fail_pages = true;
        gate.release_one();
        assert_eq!(gate.entered.recv().await, Some(EventSeq(1)));
        let WsFrame::Text(event) = frames.try_recv().unwrap() else {
            panic!("expected first hello event")
        };
        assert_eq!(
            serde_json::from_str::<Value>(&event).unwrap()["payload"]["event_seq"],
            1
        );
        assert!(frames.try_recv().is_err());
        assert_eq!(sync.page_calls(), 2);
        sync.open_gate(&gate);
        let (mut handler, result) = task.await.unwrap();
        assert!(matches!(result.unwrap(), Some(WsFrame::Text(_))));
        assert_eq!(handler.poll_position, None);
        assert!(handler.wake_rx.is_some());
        assert!(frames.try_recv().is_err());
        let calls = sync.page_calls();
        handler.safety_poll(true).await.unwrap();
        assert_eq!(sync.page_calls(), calls);

        sync.state.lock().unwrap().fail_pages = false;
        bus.publish(identity.user_id, EventSeq(2)).await.unwrap();
        handler.next_wake().await.unwrap();
        handler.catch_up().await.unwrap();
        let WsFrame::Text(event) = frames.try_recv().unwrap() else {
            panic!("expected wake event")
        };
        assert_eq!(
            serde_json::from_str::<Value>(&event).unwrap()["payload"]["event_seq"],
            2
        );
        assert_eq!(handler.poll_position, None);
        assert_eq!(sync.page_calls(), calls + 1);
        handler.safety_poll(true).await.unwrap();
        assert_eq!(sync.page_calls(), calls + 1);
        assert!(frames.try_recv().is_err());

        assert!(
            handler
                .handle_sync_hello(None, json!({"cursor": 2}))
                .await
                .unwrap()
                .is_none()
        );
        assert_eq!(handler.poll_position, Some(EventSeq(2)));
        let WsFrame::Text(caught_up) = frames.try_recv().unwrap() else {
            panic!("expected caught_up")
        };
        assert_eq!(
            serde_json::from_str::<Value>(&caught_up).unwrap()["type"],
            "sync.caught_up"
        );
        receipts.push_ack_result(Err(ReceiptsError::ResetRequired { head: EventSeq(2) }));
        assert!(
            handler
                .handle_sync_ack(None, json!({"cursor": 2}))
                .await
                .unwrap()
                .is_some()
        );
        assert_eq!(handler.poll_position, None);
        let calls = sync.page_calls();
        handler.safety_poll(true).await.unwrap();
        assert_eq!(sync.page_calls(), calls);
        assert!(frames.try_recv().is_err());
    }

    #[tokio::test(start_paused = true)]
    async fn safety_poll_no_position_skips_queries_and_counts_each_tick() {
        let identity = ConnectionIdentity {
            user_id: UserId(Uuid::from_u128(1)),
            device_id: DeviceId(Uuid::from_u128(2)),
            session_id: SessionId(Uuid::from_u128(3)),
            family: None,
        };
        let sync = Arc::new(FakeSync::default());
        let receipts = Arc::new(FakeReceipts::default());
        let metrics = Arc::new(PollCounts::default());
        let (handle, mut frames) = ConnectionHandle::channel(0);
        let mut handler = WsHandler::new(
            identity,
            Arc::new(FakeMessaging::default()),
            Arc::clone(&sync),
            Arc::clone(&receipts),
            Arc::new(InProcessWakeBus::default()),
            SendLimiter::default(),
            handle,
        )
        .with_poll_metrics(metrics.clone());

        assert!(handler.wake_rx.is_none());
        handler.safety_poll(true).await.unwrap();
        assert_eq!(sync.page_calls(), 0);
        assert!(frames.try_recv().is_err());
        assert_eq!(
            *metrics.0.lock().unwrap(),
            vec![SafetyPollOutcome::NoPosition]
        );

        sync.state.lock().unwrap().fail_pages = true;
        let mut gate = sync.gate_pages();
        let (hello, ()) = tokio::join!(
            handler.handle_sync_hello(None, json!({"cursor": 0})),
            async {
                assert_eq!(gate.entered.recv().await, Some(EventSeq(0)));
                sync.open_gate(&gate);
            }
        );
        assert!(matches!(hello.unwrap(), Some(WsFrame::Text(_))));
        assert_eq!(handler.poll_position, None);
        assert_eq!(sync.page_calls(), 1);
        handler.safety_poll(true).await.unwrap();
        assert_eq!(sync.page_calls(), 1);
        assert!(frames.try_recv().is_err());
        assert_eq!(
            *metrics.0.lock().unwrap(),
            vec![SafetyPollOutcome::NoPosition; 2]
        );

        sync.state.lock().unwrap().fail_pages = false;
        assert!(
            handler
                .handle_sync_hello(None, json!({"cursor": 0}))
                .await
                .unwrap()
                .is_none()
        );
        assert!(matches!(frames.try_recv(), Ok(WsFrame::Text(_))));
        assert_eq!(handler.poll_position, Some(EventSeq(0)));
        receipts.push_ack_result(Err(ReceiptsError::ResetRequired { head: EventSeq(0) }));
        assert!(matches!(
            handler
                .handle_sync_ack(None, json!({"cursor": 0}))
                .await
                .unwrap(),
            Some(WsFrame::Text(_))
        ));
        assert_eq!(handler.poll_position, None);
        assert!(handler.wake_rx.is_none());
        handler.safety_poll(true).await.unwrap();
        assert_eq!(sync.page_calls(), 2);
        assert!(frames.try_recv().is_err());
        assert_eq!(
            *metrics.0.lock().unwrap(),
            vec![SafetyPollOutcome::NoPosition; 3]
        );

        let (sender, receiver) = watch::channel(None);
        handler.wake_rx = Some(receiver);
        drop(sender);
        tokio::select! {
            biased;
            _ = handler.next_wake() => panic!("closed wake receiver cannot produce a page"),
            _ = tokio::task::yield_now() => {}
        }
        assert!(handler.wake_rx.is_none());
        handler.safety_poll(true).await.unwrap();
        assert_eq!(sync.page_calls(), 2);
        assert!(frames.try_recv().is_err());
        assert_eq!(
            *metrics.0.lock().unwrap(),
            vec![SafetyPollOutcome::NoPosition; 4]
        );
        assert!(
            handler
                .handle_sync_hello(None, json!({"cursor": 0}))
                .await
                .unwrap()
                .is_none()
        );
        assert!(matches!(frames.try_recv(), Ok(WsFrame::Text(_))));
        handler.safety_poll(true).await.unwrap();
        assert_eq!(sync.page_calls(), 4);
        assert_eq!(handler.poll_position, Some(EventSeq(0)));
        assert!(frames.try_recv().is_err());
        assert_eq!(
            metrics.0.lock().unwrap().last(),
            Some(&SafetyPollOutcome::Current)
        );
    }

    #[tokio::test(start_paused = true)]
    async fn safety_poll_position_requires_caught_up_queue_success() {
        let identity = ConnectionIdentity {
            user_id: UserId(Uuid::from_u128(1)),
            device_id: DeviceId(Uuid::from_u128(2)),
            session_id: SessionId(Uuid::from_u128(3)),
            family: None,
        };
        let sync = Arc::new(FakeSync::default());
        let (handle, mut frames) = ConnectionHandle::channel(0);
        for _ in 0..relay_protocol::limits::OUTBOUND_BUFFER_FRAMES {
            handle.try_send(WsFrame::Pong(Vec::new())).unwrap();
        }
        let mut handler = WsHandler::new(
            identity,
            Arc::new(FakeMessaging::default()),
            Arc::clone(&sync),
            Arc::new(FakeReceipts::default()),
            Arc::new(InProcessWakeBus::default()),
            SendLimiter::default(),
            handle,
        );
        assert!(
            handler
                .handle_sync_hello(None, json!({"cursor": 0}))
                .await
                .unwrap()
                .is_none()
        );
        assert_eq!(sync.page_calls(), 1);
        assert_eq!(handler.poll_position, None);
        for _ in 0..relay_protocol::limits::OUTBOUND_BUFFER_FRAMES {
            assert!(matches!(frames.try_recv(), Ok(WsFrame::Pong(_))));
        }
        assert!(frames.try_recv().is_err());
    }

    #[test]
    fn frame_during_a_page_read_waits_and_the_event_arrives_exactly_once() {
        run_with_deadline(async {
            let mut h = Harness::start_live().await;
            let mut gate = h.sync.gate_pages();
            h.commit_events(1..=1);
            h.wake(1).await;
            assert_eq!(gate.entered().await, EventSeq(0));

            let message = h.queue_message().await;
            h.expect_silence().await;
            assert_eq!(h.messaging.state.lock().unwrap().calls, 0);

            // No other wake and no reconnect: the event arrives from the same page read.
            h.sync.open_gate(&gate);
            h.expect_events(1..=1).await;
            h.expect_reply(message, "message.accepted").await;
            assert_eq!(h.sync.page_calls(), 2);
            h.expect_only_marker(2).await;
            h.shutdown().await;
        });
    }

    #[test]
    fn frames_during_a_catch_up_take_turns_with_its_pages() {
        run_with_deadline(async {
            let mut h = Harness::start_live().await;
            h.sync.state.lock().unwrap().page_size = 2;
            let mut gate = h.sync.gate_pages();
            h.commit_events(1..=5);
            h.wake(5).await;
            assert_eq!(gate.entered().await, EventSeq(0));

            // A rejected hello does not replace the stream, so it must not drop the wake either.
            let bad_hello = h.queue("sync.hello", json!({ "wrong": true })).await;
            let bad_ack = h.queue("sync.ack", json!({ "wrong": true })).await;
            let bad_type = h.queue("error", json!({})).await;
            let message = h.queue_message().await;
            h.expect_silence().await;

            gate.release_one();
            h.expect_events(1..=2).await;
            h.expect_reply(bad_hello, "error").await;
            assert_eq!(gate.entered().await, EventSeq(2));
            h.expect_silence().await;
            gate.release_one();
            h.expect_events(3..=4).await;
            h.expect_reply(bad_ack, "error").await;
            assert_eq!(gate.entered().await, EventSeq(4));
            h.expect_silence().await;
            h.sync.open_gate(&gate);
            h.expect_events(5..=5).await;
            h.expect_reply(bad_type, "error").await;
            h.expect_reply(message, "message.accepted").await;
            assert_eq!(h.sync.page_calls(), 1 + 3);
            h.expect_only_marker(6).await;
            h.shutdown().await;
        });
    }

    #[test]
    fn frame_during_a_later_page_does_not_restart_the_catch_up() {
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

            let message = h.queue_message().await;
            h.expect_silence().await;

            h.sync.open_gate(&gate);
            h.expect_events(3..=4).await;
            h.expect_reply(message, "message.accepted").await;
            h.expect_events(5..=5).await;
            assert_eq!(h.sync.page_calls(), 4);
            h.expect_only_marker(6).await;
            h.shutdown().await;
        });
    }

    #[test]
    fn wakes_published_while_a_page_is_blocked_need_one_more_catch_up_at_most() {
        run_with_deadline(async {
            for with_frame in [false, true] {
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
                let mut message = None;
                if with_frame {
                    message = Some(h.queue_message().await);
                    h.expect_silence().await;
                }
                h.sync.open_gate(&gate);
                h.expect_events(1..=1).await;
                if let Some(message) = message {
                    h.expect_reply(message, "message.accepted").await;
                }
                h.expect_events(2..=4).await;
                assert_eq!(h.sync.page_calls(), 3);
                h.expect_only_marker(5).await;
                h.shutdown().await;
            }

            // Wakes for events that the blocked page already contains need no other page.
            let mut h = Harness::start_live().await;
            let mut gate = h.sync.gate_pages();
            h.commit_events(1..=4);
            h.wake(1).await;
            assert_eq!(gate.entered().await, EventSeq(0));
            for seq in 2..=4 {
                h.wake(seq).await;
            }
            h.sync.open_gate(&gate);
            h.expect_events(1..=4).await;
            h.expect_silence().await;
            assert_eq!(h.sync.page_calls(), 2);
            h.expect_only_marker(5).await;
            h.shutdown().await;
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
    fn reset_drops_the_owed_wake_and_a_new_hello_misses_nothing() {
        run_with_deadline(async {
            let mut h = Harness::start_live().await;
            h.sync.state.lock().unwrap().reset_if_after_above_or_lag = Some(0);
            let mut gate = h.sync.gate_pages();
            h.commit_events(1..=1);
            h.wake(1).await;
            assert_eq!(gate.entered().await, EventSeq(0));
            let message = h.queue_message().await;
            h.expect_silence().await;

            // A wake during the reset belongs to the stream that ends here.
            h.commit_events(2..=2);
            h.wake(2).await;
            h.sync.open_gate(&gate);
            let reset = h.recv_json().await;
            assert_eq!(reset["type"], "sync.reset_required");
            assert_eq!(reset["payload"]["head"], 1);
            h.expect_reply(message, "message.accepted").await;
            h.sync.state.lock().unwrap().reset_if_after_above_or_lag = None;

            // Nothing is paged or sent before the client says hello again.
            h.commit_events(3..=3);
            h.wake(3).await;
            h.send_message().await;
            h.wake(3).await;
            h.send_message().await;
            h.expect_silence().await;
            assert_eq!(h.sync.page_calls(), 2);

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
            assert_eq!(h.sync.page_calls(), 4);
            h.expect_only_marker(5).await;
            h.shutdown().await;
        });
    }

    #[test]
    fn unrepresentable_event_in_a_later_page_resets_after_the_events_of_the_earlier_page() {
        run_with_deadline(async {
            for live in [false, true] {
                let mut h = Harness::start_live().await;
                // Events 1 to 100 fill the first page. The head moves on before it is read again.
                h.sync.state.lock().unwrap().service = Some(Arc::new(SyncService::new(
                    NoUow,
                    BadEventLog {
                        bad_seq: 150,
                        heads: Mutex::new(VecDeque::from([160, 160, 170])),
                    },
                )));
                let hello = if live {
                    h.wake(160).await;
                    None
                } else {
                    Some(h.queue("sync.hello", json!({ "cursor": 0 })).await)
                };
                h.expect_events(1..=100).await;
                let reset = h.recv_json().await;
                assert_eq!(reset["type"], "sync.reset_required", "{reset}");
                assert_eq!(
                    reset.get("request_id").and_then(Value::as_str),
                    hello.map(|id| id.to_string()).as_deref()
                );
                assert_eq!(reset["payload"], json!({ "head": 170 }));

                // No caught_up frame follows, and a later wake reads and sends nothing.
                h.expect_silence().await;
                h.wake(171).await;
                h.expect_silence().await;
                assert_eq!(h.sync.page_calls(), 1 + 2);
                h.shutdown().await;
            }
        });
    }

    #[test]
    fn counter_behind_an_event_answers_internal_once_without_a_reset() {
        if crate::telemetry::passed_in_own_process(
            module_path!(),
            "counter_behind_an_event_answers_internal_once_without_a_reset",
        ) {
            return;
        }
        run_with_deadline(async {
            let (logs, _guard) = crate::telemetry::capture_logs();
            let mut h = Harness::start_live().await;
            let captured = || String::from_utf8(logs.lock().unwrap().clone()).unwrap();
            h.commit_events(1..=1);
            for (pages, error) in [
                (3, SyncError::CounterBehindEvent),
                // `SyncService` never returns this one. It must not become a reset either.
                (
                    5,
                    SyncError::Unrepresentable {
                        event_seq: EventSeq(1),
                        reason: UnrepresentableReason::UnknownEventType,
                    },
                ),
            ] {
                h.sync.state.lock().unwrap().next_error = Some(error);
                h.wake(1).await;
                let frame = h.recv_json().await;
                assert_eq!(frame["type"], "error", "{frame}");
                assert_eq!(frame["payload"]["code"], "internal");
                assert!(frame.get("request_id").is_none());
                h.expect_silence().await;

                h.sync.state.lock().unwrap().next_error = Some(error);
                let hello = h.queue("sync.hello", json!({ "cursor": 0 })).await;
                let frame = h.recv_json().await;
                assert_eq!(frame["type"], "error", "{frame}");
                assert_eq!(frame["payload"]["code"], "internal");
                assert_eq!(frame["request_id"], hello.to_string());
                h.expect_silence().await;
                assert_eq!(h.sync.page_calls(), pages);
            }
            // `SyncService` has logged the decision; only a storage failure is logged here.
            assert_eq!(captured(), "");
            h.sync.state.lock().unwrap().fail_pages = true;
            h.wake(1).await;
            assert_eq!(h.recv_json().await["payload"]["code"], "internal");
            assert_eq!(captured().matches("sync page failed").count(), 1);
            h.shutdown().await;
        });
    }

    #[test]
    fn new_hello_replaces_an_owed_page_even_when_its_own_page_fails() {
        run_with_deadline(async {
            for fails in [false, true] {
                let mut h = Harness::start_live().await;
                h.sync.state.lock().unwrap().page_size = 1;
                let mut gate = h.sync.gate_pages();
                h.commit_events(1..=2);
                h.wake(2).await;
                assert_eq!(gate.entered().await, EventSeq(0));

                // The hello gets its turn after the first page, while the second is still owed.
                h.sync.state.lock().unwrap().fail_pages = fails;
                h.hello(0).await;
                h.expect_silence().await;
                gate.release_one();
                h.expect_events(1..=1).await;
                assert_eq!(gate.entered().await, EventSeq(0));
                h.sync.open_gate(&gate);
                if fails {
                    // Only the hello fails: the replaced wake adds no page and no second error.
                    let error = h.recv_json().await;
                    assert_eq!(error["payload"]["code"], "internal");
                    assert!(error.get("request_id").is_some());
                    h.send_message().await;
                    h.sync.state.lock().unwrap().fail_pages = false;
                    assert_eq!(h.sync.page_calls(), 3);
                    h.commit_events(3..=3);
                    h.wake(3).await;
                    h.expect_events(2..=3).await;
                } else {
                    // Its cursor is older than what this connection got, so event 1 comes again.
                    h.expect_events(1..=2).await;
                    assert_eq!(h.recv_json().await["type"], "sync.caught_up");
                    h.expect_silence().await;
                    assert_eq!(h.sync.page_calls(), 4);
                }
                h.expect_only_marker(3 + u64::from(fails)).await;
                h.shutdown().await;
            }
        });
    }

    #[test]
    fn hello_queued_behind_the_last_page_replays_or_fails_on_its_own() {
        run_with_deadline(async {
            for fails in [false, true] {
                let mut h = Harness::start_live().await;
                h.sync.state.lock().unwrap().fail_pages = fails;
                let mut gate = h.sync.gate_pages();
                h.commit_events(1..=1);
                h.wake(1).await;
                assert_eq!(gate.entered().await, EventSeq(0));
                h.hello(0).await;
                h.expect_silence().await;
                h.sync.open_gate(&gate);
                if fails {
                    // Two reads failed, and each reports its own error.
                    for from_hello in [false, true] {
                        let error = h.recv_json().await;
                        assert_eq!(error["payload"]["code"], "internal");
                        assert_eq!(error.get("request_id").is_some(), from_hello);
                    }
                } else {
                    h.expect_events(1..=1).await;
                    h.expect_events(1..=1).await;
                    assert_eq!(h.recv_json().await["type"], "sync.caught_up");
                }
                h.expect_silence().await;
                assert_eq!(h.sync.page_calls(), 3);
                h.sync.state.lock().unwrap().fail_pages = false;
                if fails {
                    h.commit_events(2..=2);
                    h.wake(2).await;
                    h.expect_events(1..=2).await;
                }
                h.expect_only_marker(2 + u64::from(fails)).await;
                h.shutdown().await;
            }
        });
    }

    #[test]
    fn wake_paging_error_is_reported_once_and_the_next_wake_catches_up() {
        run_with_deadline(async {
            let mut h = Harness::start_live().await;
            h.sync.state.lock().unwrap().fail_pages = true;
            let mut gate = h.sync.gate_pages();
            h.commit_events(1..=1);
            h.wake(1).await;
            assert_eq!(gate.entered().await, EventSeq(0));
            let message = h.queue_message().await;
            h.expect_silence().await;
            h.sync.open_gate(&gate);

            let error = h.recv_json().await;
            assert_eq!(error["type"], "error");
            assert_eq!(error["payload"]["code"], "internal");
            assert_eq!(error["payload"]["retryable"], true);
            assert!(error.get("request_id").is_none());
            h.expect_reply(message, "message.accepted").await;

            // Every page still fails, so a retry loop would send more errors and count more pages.
            h.send_message().await;
            h.send_message().await;
            assert_eq!(h.sync.page_calls(), 2);

            h.sync.state.lock().unwrap().fail_pages = false;
            h.commit_events(2..=2);
            h.wake(2).await;
            h.expect_events(1..=2).await;
            assert_eq!(h.sync.page_calls(), 3);
            h.expect_only_marker(3).await;
            h.shutdown().await;
        });
    }

    #[test]
    fn flood_during_a_page_read_neither_restarts_nor_delays_the_event() {
        run_with_deadline(async {
            let mut h = Harness::start_live().await;
            let mut gate = h.sync.gate_pages();
            h.commit_events(1..=1);
            h.wake(1).await;
            assert_eq!(gate.entered().await, EventSeq(0));

            // The hello took one token: hold 99 admitted pings behind the page read.
            for _ in 0..99 {
                h.in_tx.send(Ok(WsFrame::Ping(vec![7]))).await.unwrap();
            }
            h.expect_silence().await;
            assert_eq!(h.sync.page_calls(), 2);
            h.sync.open_gate(&gate);

            let first = tokio::time::timeout(Duration::from_secs(2), h.out_rx.recv()).await;
            let Ok(Some(WsFrame::Text(first))) = first else {
                unreachable!("the event must come before every reply: {first:?}");
            };
            assert!(first.contains(r#""event_seq":1"#));
            for _ in 0..99 {
                let reply = h.out_rx.recv().await;
                assert!(reply == Some(WsFrame::Pong(vec![7])), "{reply:?}");
            }
            // ADR-052 discards queued output at closure, so observe the warning first.
            h.in_tx.send(Ok(WsFrame::Ping(vec![7]))).await.unwrap();
            assert_eq!(h.recv_json().await["payload"]["code"], "rate_limited");
            h.in_tx.send(Ok(WsFrame::Ping(vec![7]))).await.unwrap();
            assert_eq!(h.recv_close().await, Some(4009));
            assert_eq!(h.sync.page_calls(), 2);
            h.shutdown().await;
        });
    }

    #[test]
    fn frame_refusal_streak_resets_after_an_admitted_frame() {
        run_with_deadline(async {
            let mut h = Harness::start();
            for _ in 0..100 {
                h.in_tx.send(Ok(WsFrame::Pong(vec![]))).await.unwrap();
            }
            h.in_tx.send(Ok(WsFrame::Pong(vec![]))).await.unwrap();
            assert_eq!(h.recv_json().await["payload"]["code"], "rate_limited");
            tokio::time::advance(Duration::from_millis(20)).await;
            h.in_tx.send(Ok(WsFrame::Pong(vec![]))).await.unwrap();
            h.in_tx.send(Ok(WsFrame::Pong(vec![]))).await.unwrap();
            assert_eq!(h.recv_json().await["payload"]["code"], "rate_limited");
            h.in_tx.send(Ok(WsFrame::Pong(vec![]))).await.unwrap();
            assert_eq!(h.recv_close().await, Some(4009));
            h.shutdown().await;
        });
    }

    #[test]
    fn repeated_user_send_refusals_do_not_close_the_connection() {
        run_with_deadline(async {
            let mut h = Harness::start_live().await;
            for _ in 0..20 {
                h.send_message().await;
            }
            for _ in 0..3 {
                h.queue_message().await;
                assert_eq!(h.recv_json().await["payload"]["code"], "rate_limited");
            }
            h.in_tx.send(Ok(WsFrame::Ping(vec![7]))).await.unwrap();
            assert_eq!(h.out_rx.recv().await, Some(WsFrame::Pong(vec![7])));
            h.shutdown().await;
        });
    }

    #[test]
    fn pages_and_frames_strictly_alternate_while_both_are_ready() {
        run_with_deadline(async {
            // Pages of 100 events also spend the task budget in `write_frames`.
            for page_size in [1, 100] {
                let mut h = Harness::start_live().await;
                h.sync.state.lock().unwrap().page_size = page_size;
                let page_size = u64::try_from(page_size).unwrap();
                let mut gate = h.sync.gate_pages();
                h.commit_events(1..=20 * page_size);
                h.wake(20 * page_size).await;
                assert_eq!(gate.entered().await, EventSeq(0));
                for _ in 0..25 {
                    h.in_tx.send(Ok(WsFrame::Ping(vec![7]))).await.unwrap();
                }
                h.sync.open_gate(&gate);

                for page in 0..20 {
                    let first = page * page_size + 1;
                    h.expect_events(first..=first + page_size - 1).await;
                    let reply = h.out_rx.recv().await;
                    assert!(reply == Some(WsFrame::Pong(vec![7])), "{reply:?}");
                }
                assert_eq!(h.sync.page_calls(), 1 + 20);
                h.shutdown().await;
            }
        });
    }

    #[test]
    fn wake_streams_more_than_the_outbound_buffer_from_instantly_ready_pages() {
        run_with_deadline(async {
            let mut h = Harness::start_live().await;
            h.sync.state.lock().unwrap().page_size = 100;
            h.commit_events(1..=1_000);
            h.wake(1_000).await;
            h.expect_events(1..=1_000).await;
            assert_eq!(h.sync.page_calls(), 1 + 10);
            h.expect_only_marker(1_001).await;
            h.shutdown().await;
        });
    }

    #[test]
    fn every_close_trigger_drops_a_blocked_page_within_the_close_deadline() {
        type Trigger = fn(&Harness);
        let triggers: [(Trigger, u16); 6] = [
            (|h| h.drain.cancel(), 4010),
            (|h| h.handle.revoke.cancel(), 4002),
            (|h| h.handle.replace.cancel(), 4012),
            (|h| h.handle.overflow.cancel(), 4008),
            (
                |h| {
                    let preface = WsFrame::Text("{}".into());
                    h.handle
                        .trigger_close_with_preface(preface, CloseCode::ProtocolViolation);
                },
                4003,
            ),
            (|h| h.handle.trigger_peer_close(Some(1000)), 1000),
        ];
        run_with_deadline(async move {
            for (trigger, code) in triggers {
                for block_close in [false, true] {
                    let mut h = Harness::start_live_with(block_close).await;
                    let mut gate = h.sync.gate_pages();
                    h.commit_events(1..=1);
                    h.wake(1).await;
                    assert_eq!(gate.entered().await, EventSeq(0));
                    h.queue_message().await;
                    h.expect_silence().await;
                    assert_eq!(gate.blocked_pages(), 1);

                    // The page is never released.
                    let started = tokio::time::Instant::now();
                    trigger(&h);
                    if block_close {
                        while let Ok(Some(_)) =
                            tokio::time::timeout(Duration::from_millis(1), h.out_rx.recv()).await
                        {
                        }
                        assert_eq!(gate.blocked_pages(), 0);
                    } else {
                        assert_eq!(h.recv_close().await, Some(code));
                        assert_eq!(gate.blocked_pages(), 0);
                    }
                    while let Some(res) = h.tasks.join_next().await {
                        res.unwrap().unwrap();
                    }
                    let expected = if block_close {
                        CLOSE_TIMEOUT
                    } else {
                        Duration::ZERO
                    };
                    assert_eq!(started.elapsed(), expected, "close code {code}");
                    assert_eq!(h.messaging.state.lock().unwrap().calls, 0);
                    assert_eq!(h.sync.page_calls(), 2);
                    assert!(h.registry.is_empty());
                }
            }
        });
    }

    #[test]
    fn idle_timeout_ends_a_connection_whose_page_never_returns() {
        run_with_paused_limit(IDLE_TIMEOUT + Duration::from_secs(1), async {
            let mut h = Harness::start_live().await;
            let mut gate = h.sync.gate_pages();
            h.commit_events(1..=1);
            h.wake(1).await;
            assert_eq!(gate.entered().await, EventSeq(0));
            tokio::time::advance(IDLE_TIMEOUT / 2).await;
            // This frame waits for the page, so it is not activity yet.
            h.queue_message().await;
            h.expect_silence_except_heartbeats(IDLE_TIMEOUT / 2 - Duration::from_millis(1))
                .await;
            assert_eq!(gate.blocked_pages(), 1);
            assert_eq!(h.recv_close().await, Some(1000));
            assert_eq!(gate.blocked_pages(), 0);
            h.shutdown().await;
        });
    }

    #[tokio::test]
    async fn sync_ack_and_conversation_read_success_identity_and_envelope_validation() {
        let mut h = Harness::start();
        let conv = ConversationId(Uuid::from_u128(0xC0));

        // Success sends no reply frame and passes connection identity (ignoring any extra fields).
        h.send_json(json!({
            "version": 1,
            "type": "sync.ack",
            "request_id": Uuid::now_v7(),
            "payload": {
                "cursor": 7,
                "user_id": Uuid::from_u128(999),
                "device_id": Uuid::from_u128(888)
            }
        }))
        .await;
        h.send_json(json!({
            "version": 1,
            "type": "conversation.read",
            "request_id": Uuid::now_v7(),
            "payload": {
                "conversation_id": conv,
                "last_read_sequence": 4,
                "user_id": Uuid::from_u128(999),
                "device_id": Uuid::from_u128(888)
            }
        }))
        .await;
        // A following message.send acts as an ordering barrier: both receipts finished with no reply.
        h.send_message().await;
        assert_eq!(
            h.receipts.ack_calls(),
            vec![(h.identity.user_id, h.identity.device_id, EventSeq(7))]
        );
        assert_eq!(
            h.receipts.read_calls(),
            vec![(
                h.identity.user_id,
                h.identity.device_id,
                conv,
                SequenceNumber(4)
            )]
        );
        assert_eq!(
            h.receipt_metrics
                .count(ReceiptOperation::Ack, ReceiptOutcome::Advanced),
            1
        );
        assert_eq!(
            h.receipt_metrics
                .count(ReceiptOperation::Read, ReceiptOutcome::Advanced),
            1
        );

        // Missing request_id or non-object payload on sync.ack or conversation.read -> invalid_frame
        // without calling the receipt writer (`PRO-007`).
        let ack_count_before = h.receipts.ack_calls().len();
        let read_count_before = h.receipts.read_calls().len();
        for (frame_type, payload) in [
            ("sync.ack", json!({ "cursor": 1 })),
            (
                "conversation.read",
                json!({ "conversation_id": conv, "last_read_sequence": 1 }),
            ),
        ] {
            h.send_json(json!({
                "version": 1,
                "type": frame_type,
                "payload": payload
            }))
            .await;
            let err = h.recv_json().await;
            assert_eq!(err["type"], "error");
            assert!(err.get("request_id").is_none());
            assert_eq!(err["payload"]["code"], "invalid_frame");
            assert_eq!(err["payload"]["retryable"], false);
        }
        for (frame_type, bad_payload) in [
            ("sync.ack", json!([1])),
            ("sync.ack", json!("bad")),
            ("sync.ack", json!({ "wrong": true })),
            ("conversation.read", json!([1])),
            ("conversation.read", json!(Value::Null)),
            ("conversation.read", json!({ "conversation_id": conv })),
        ] {
            let req = Uuid::now_v7();
            h.send_json(json!({
                "version": 1,
                "type": frame_type,
                "request_id": req,
                "payload": bad_payload
            }))
            .await;
            let err = h.recv_json().await;
            assert_eq!(err["type"], "error");
            assert_eq!(err["request_id"], req.to_string());
            assert_eq!(err["payload"]["code"], "invalid_frame");
            assert_eq!(err["payload"]["retryable"], false);
        }
        assert_eq!(h.receipts.ack_calls().len(), ack_count_before);
        assert_eq!(h.receipts.read_calls().len(), read_count_before);

        h.shutdown().await;
    }

    #[tokio::test]
    async fn receipt_errors_map_exhaustively_with_retryable_and_stop_stream_and_logs() {
        // Non-closing errors leave the socket usable and echo `request_id`.
        let (logs, _guard) = crate::telemetry::capture_logs();
        let captured = || String::from_utf8(logs.lock().unwrap().clone()).unwrap();
        let mut h = Harness::start_live().await;
        let conv = ConversationId(Uuid::from_u128(0xC1));

        // 1. InvalidCursor on ack -> invalid_frame, retryable = false.
        h.receipts
            .push_ack_result(Err(ReceiptsError::InvalidCursor));
        let req = Uuid::now_v7();
        h.send_json(json!({
            "version": 1,
            "type": "sync.ack",
            "request_id": req,
            "payload": { "cursor": 999 }
        }))
        .await;
        let err = h.recv_json().await;
        assert_eq!(err["type"], "error");
        assert_eq!(err["request_id"], req.to_string());
        assert_eq!(err["payload"]["code"], "invalid_frame");
        assert_eq!(err["payload"]["retryable"], false);

        // 2. InvalidReadSequence on read -> invalid_frame, retryable = false.
        h.receipts
            .push_read_result(Err(ReceiptsError::InvalidReadSequence));
        let req = Uuid::now_v7();
        h.send_json(json!({
            "version": 1,
            "type": "conversation.read",
            "request_id": req,
            "payload": { "conversation_id": conv, "last_read_sequence": 999 }
        }))
        .await;
        let err = h.recv_json().await;
        assert_eq!(err["type"], "error");
        assert_eq!(err["request_id"], req.to_string());
        assert_eq!(err["payload"]["code"], "invalid_frame");
        assert_eq!(err["payload"]["retryable"], false);

        // 3. NotFound on read -> forbidden, retryable = false, identical message.
        h.receipts.push_read_result(Err(ReceiptsError::NotFound));
        let req = Uuid::now_v7();
        h.send_json(json!({
            "version": 1,
            "type": "conversation.read",
            "request_id": req,
            "payload": { "conversation_id": conv, "last_read_sequence": 1 }
        }))
        .await;
        let err = h.recv_json().await;
        assert_eq!(err["type"], "error");
        assert_eq!(err["request_id"], req.to_string());
        assert_eq!(err["payload"]["code"], "forbidden");
        assert_eq!(err["payload"]["retryable"], false);
        assert_eq!(err["payload"]["message"], "not a member of conversation");

        // 4. Storage on ack and read -> internal, retryable = true, error! log without user/conv.
        h.receipts
            .push_ack_result(Err(ReceiptsError::Storage(StorageError)));
        let req_ack_storage = Uuid::now_v7();
        h.send_json(json!({
            "version": 1,
            "type": "sync.ack",
            "request_id": req_ack_storage,
            "payload": { "cursor": 42 }
        }))
        .await;
        let err = h.recv_json().await;
        assert_eq!(err["type"], "error");
        assert_eq!(err["request_id"], req_ack_storage.to_string());
        assert_eq!(err["payload"]["code"], "internal");
        assert_eq!(err["payload"]["retryable"], true);

        h.receipts
            .push_read_result(Err(ReceiptsError::Storage(StorageError)));
        let req_read_storage = Uuid::now_v7();
        h.send_json(json!({
            "version": 1,
            "type": "conversation.read",
            "request_id": req_read_storage,
            "payload": { "conversation_id": conv, "last_read_sequence": 42 }
        }))
        .await;
        let err = h.recv_json().await;
        assert_eq!(err["type"], "error");
        assert_eq!(err["request_id"], req_read_storage.to_string());
        assert_eq!(err["payload"]["code"], "internal");
        assert_eq!(err["payload"]["retryable"], true);

        // 5. ResetRequired on ack -> sync.reset_required { head: Some(head) }, stops stream until hello.
        h.receipts
            .push_ack_result(Err(ReceiptsError::ResetRequired { head: EventSeq(55) }));
        let req_reset = Uuid::now_v7();
        h.send_json(json!({
            "version": 1,
            "type": "sync.ack",
            "request_id": req_reset,
            "payload": { "cursor": 1 }
        }))
        .await;
        let reset = h.recv_json().await;
        assert_eq!(reset["type"], "sync.reset_required");
        assert_eq!(reset["request_id"], req_reset.to_string());
        assert_eq!(reset["payload"]["head"], 55);

        // Stream is stopped: a committed wake triggers no page read until a new hello.
        let calls_before = h.sync.page_calls();
        h.commit_events(1..=1);
        h.wake(1).await;
        h.send_message().await;
        assert_eq!(h.sync.page_calls(), calls_before);

        // A new hello resumes streaming.
        h.hello(0).await;
        h.expect_events(1..=1).await;
        assert_eq!(h.recv_json().await["type"], "sync.caught_up");
        h.shutdown().await;

        // 6. Inactive causes close with 4002 (DeviceRevoked, UserDeleted) or 4001 (UnknownDevice).
        for (is_ack, cause, expected_close) in [
            (true, InactiveCause::DeviceRevoked, 4002),
            (true, InactiveCause::UserDeleted, 4002),
            (true, InactiveCause::UnknownDevice, 4001),
            (false, InactiveCause::DeviceRevoked, 4002),
            (false, InactiveCause::UserDeleted, 4002),
            (false, InactiveCause::UnknownDevice, 4001),
        ] {
            let mut h = Harness::start();
            let req = Uuid::now_v7();
            if is_ack {
                h.receipts
                    .push_ack_result(Err(ReceiptsError::Inactive(cause)));
                h.send_json(json!({
                    "version": 1,
                    "type": "sync.ack",
                    "request_id": req,
                    "payload": { "cursor": 1 }
                }))
                .await;
            } else {
                h.receipts
                    .push_read_result(Err(ReceiptsError::Inactive(cause)));
                h.send_json(json!({
                    "version": 1,
                    "type": "conversation.read",
                    "request_id": req,
                    "payload": { "conversation_id": conv, "last_read_sequence": 1 }
                }))
                .await;
            }
            assert_eq!(h.recv_close().await, Some(expected_close));
            while let Some(res) = h.tasks.join_next().await {
                res.unwrap().unwrap();
            }
            assert!(h.registry.is_empty());
        }

        // SEC-001: logs contain device_id, request_id, operation; never user_id or conversation_id.
        let log_text = captured();
        assert!(log_text.contains("receipt storage failed"));
        assert!(log_text.contains("receipt caller device missing or not owned"));
        assert!(log_text.contains(&Uuid::from_u128(7_000_000_000).to_string()));
        assert!(log_text.contains(&req_ack_storage.to_string()));
        assert!(log_text.contains(&req_read_storage.to_string()));
        assert!(!log_text.contains(&Uuid::from_u128(1).to_string()));
        assert!(!log_text.contains(&conv.0.to_string()));
    }

    #[test]
    fn receipt_flood_hits_frame_limit_without_reaching_writer_and_leaves_other_connection_working()
    {
        run_with_deadline(async {
            let mut h1 = Harness::start();
            let mut h2 = Harness::start();
            let conv = ConversationId(Uuid::from_u128(0xC2));

            // 100 mixed ack and read frames consume the SEC-022 burst of 100.
            for i in 0..100u64 {
                if i % 2 == 0 {
                    h1.send_json(json!({
                        "version": 1,
                        "type": "sync.ack",
                        "request_id": Uuid::now_v7(),
                        "payload": { "cursor": i + 1 }
                    }))
                    .await;
                } else {
                    h1.send_json(json!({
                        "version": 1,
                        "type": "conversation.read",
                        "request_id": Uuid::now_v7(),
                        "payload": { "conversation_id": conv, "last_read_sequence": i + 1 }
                    }))
                    .await;
                }
            }
            // 101st frame gets rate_limited and never reaches FakeReceipts.
            let refused_req = Uuid::now_v7();
            h1.send_json(json!({
                "version": 1,
                "type": "sync.ack",
                "request_id": refused_req,
                "payload": { "cursor": 999 }
            }))
            .await;

            let err = h1.recv_json().await;
            assert_eq!(err["type"], "error");
            assert_eq!(err["request_id"], refused_req.to_string());
            assert_eq!(err["payload"]["code"], "rate_limited");
            assert_eq!(err["payload"]["retryable"], true);
            assert_eq!(err["payload"]["retry_after_ms"], 20);
            h1.expect_silence().await;
            assert_eq!(h1.receipts.ack_calls().len(), 50);
            assert_eq!(h1.receipts.read_calls().len(), 50);

            // A second connection stays completely unaffected.
            h2.send_json(json!({
                "version": 1,
                "type": "conversation.read",
                "request_id": Uuid::now_v7(),
                "payload": { "conversation_id": conv, "last_read_sequence": 1 }
            }))
            .await;
            h2.send_message().await;
            assert_eq!(h2.receipts.read_calls().len(), 1);

            h1.shutdown().await;
            h2.shutdown().await;
        });
    }

    #[test]
    fn twenty_one_reads_do_not_consume_message_send_bucket() {
        run_with_deadline(async {
            let mut h = Harness::start();
            let conv = ConversationId(Uuid::from_u128(0xC3));
            for seq in 1..=21 {
                h.send_json(json!({
                    "version": 1,
                    "type": "conversation.read",
                    "request_id": Uuid::now_v7(),
                    "payload": { "conversation_id": conv, "last_read_sequence": seq }
                }))
                .await;
            }
            // All 20 burst tokens of the shared message.send bucket remain available (T2).
            for _ in 0..20 {
                h.send_message().await;
            }
            assert_eq!(h.receipts.read_calls().len(), 21);
            assert_eq!(h.messaging.state.lock().unwrap().calls, 20);
            h.shutdown().await;
        });
    }

    #[test]
    fn slow_acks_and_pages_strictly_alternate_and_close_drops_blocked_receipt_without_counting() {
        run_with_deadline(async {
            // 27-A fairness: an async ack waiting on its transaction yields to a pending page on
            // the very next turn instead of starving live delivery behind queued frames.
            let mut h = Harness::start_live().await;
            h.sync.state.lock().unwrap().page_size = 1;
            let mut page_gate = h.sync.gate_pages();
            let mut receipt_gate = h.receipts.gate_calls();

            h.commit_events(1..=2);
            h.wake(2).await;
            assert_eq!(page_gate.entered().await, EventSeq(0));

            let conv = ConversationId(Uuid::from_u128(0xC4));
            let ack1 = h.queue("sync.ack", json!({ "cursor": 1 })).await;
            let read1 = h
                .queue(
                    "conversation.read",
                    json!({ "conversation_id": conv, "last_read_sequence": 1 }),
                )
                .await;
            let msg = h.queue_message().await;
            h.expect_silence().await;

            // Page 1 runs first, then ack1 takes its frame turn and holds inside ReceiptWriter.
            page_gate.release_one();
            h.expect_events(1..=1).await;
            receipt_gate.entered().await;
            h.expect_silence().await;

            // When ack1 finishes, page 2 runs BEFORE read1 or msg.
            receipt_gate.release_one();
            assert_eq!(page_gate.entered().await, EventSeq(1));
            h.sync.open_gate(&page_gate);
            h.expect_events(2..=2).await;

            // Now read1 enters ReceiptWriter and finishes, then msg runs.
            receipt_gate.entered().await;
            h.receipts.open_gate(&receipt_gate);
            h.expect_reply(msg, "message.accepted").await;
            assert_eq!(h.receipts.ack_calls().len(), 1);
            assert_eq!(h.receipts.read_calls().len(), 1);
            let _ = ack1;
            let _ = read1;
            h.shutdown().await;

            // Blocked ack or read is dropped within the close deadline and never counted.
            for is_ack in [true, false] {
                for (trigger, code) in [
                    ((|h: &Harness| h.drain.cancel()) as fn(&Harness), 4010u16),
                    (|h| h.handle.revoke.cancel(), 4002),
                    (|h| h.handle.replace.cancel(), 4012),
                    (|h| h.handle.overflow.cancel(), 4008),
                    (|h| h.handle.trigger_peer_close(Some(1000)), 1000),
                ] {
                    let mut h = Harness::start_live_with(true).await;
                    let mut gate = h.receipts.gate_calls();
                    if is_ack {
                        h.queue("sync.ack", json!({ "cursor": 1 })).await;
                    } else {
                        h.queue(
                            "conversation.read",
                            json!({ "conversation_id": conv, "last_read_sequence": 1 }),
                        )
                        .await;
                    }
                    gate.entered().await;
                    assert_eq!(gate.blocked_calls(), 1);

                    let started = tokio::time::Instant::now();
                    trigger(&h);
                    while let Ok(Some(_)) =
                        tokio::time::timeout(Duration::from_millis(1), h.out_rx.recv()).await
                    {
                    }
                    assert_eq!(gate.blocked_calls(), 0);
                    while let Some(res) = h.tasks.join_next().await {
                        res.unwrap().unwrap();
                    }
                    assert_eq!(started.elapsed(), CLOSE_TIMEOUT, "close code {code}");
                    assert_eq!(h.receipt_metrics.total(), 0);
                    assert!(h.registry.is_empty());
                }
            }
        });
    }
}
