//! Input and action ports for transport and atomic storage adapters.

use relay_domain::{ClientMessageId, ConversationId, EventSeq, MessageId, SequenceNumber};
use relay_protocol::{ErrorCode, ErrorFrame, Event, MessageAccepted, SyncCaughtUp};

/// Decoded transport inputs, with request correlation resolved by the caller.
#[derive(Clone, PartialEq, Eq)]
pub enum ServerFrame {
    /// The caller resolves own-message identity from the pointed-to message.
    Event {
        /// Decoded event payload.
        event: Event,
        /// This device's own send the event echoes, for own-message correlation.
        own_client_message_id: Option<ClientMessageId>,
    },
    /// The server finished the backlog and reports its current head.
    SyncCaughtUp(SyncCaughtUp),
    /// The cursor is older than retention; the client must replace its snapshot.
    SyncResetRequired,
    /// The server accepted a pending send.
    MessageAccepted {
        /// Local send the acknowledgement resolves.
        client_message_id: ClientMessageId,
        /// Server-assigned id and sequence for that send.
        payload: MessageAccepted,
    },
    /// The server rejected a pending send or a frame.
    Error {
        /// Local send the error resolves; `None` for errors that apply to no send.
        client_message_id: Option<ClientMessageId>,
        /// Catalog code and retry contract for the failure.
        payload: ErrorFrame,
    },
    /// A frame this client does not model; ignored without changing state.
    Unknown,
}

/// Inputs supplied by transport and atomic persistence adapters; no I/O occurs here.
#[derive(Clone, PartialEq, Eq)]
pub enum Input {
    /// The transport connected and can send.
    Connected,
    /// The transport dropped; the socket must be rebuilt after backoff.
    Disconnected,
    /// One decoded server frame.
    Frame(ServerFrame),
    /// Already persisted; submit/reload pending rows in ascending creation order.
    LocalSend {
        /// Idempotency key chosen when the send was queued.
        client_message_id: ClientMessageId,
        /// Conversation the queued send belongs to.
        conversation_id: ConversationId,
        /// Message text to transmit.
        body: String,
    },
    /// The user requeued this failed ID in durable storage; confirmed IDs stay final.
    UserRetry {
        /// Idempotency key of the failed send to allow through the next LocalSend.
        client_message_id: ClientMessageId,
    },
    /// Exactly one completion for the outstanding ApplyBatch, even after disconnect.
    BatchApplied {
        /// Durable cursor after the relocated batch committed.
        up_to: EventSeq,
    },
    /// The outstanding transaction rolled back; the durable cursor is unchanged.
    BatchFailed,
    /// The caller still owes an earlier `retry_after_ms` wait (for example across a
    /// reconnect); hold every send until [`Input::SendsResumed`].
    SendsPaused,
    /// The `retry_after_ms` wait from [`Action::PauseSends`] elapsed; resume sending.
    SendsResumed,
    /// An earlier socket was still pacing when it closed: keep sending one at a time,
    /// without a wait, until the pending queue drains (SEC-020 burst stays spent).
    PaceSends,
    /// The paced send from [`SyncMachine::paced_send_in_flight`] got no acceptance, echo
    /// or error within the caller's bound; a stale ID is ignored.
    ///
    /// [`SyncMachine::paced_send_in_flight`]: crate::SyncMachine::paced_send_in_flight
    PacedSendTimedOut {
        /// Idempotency key of the paced send that went unanswered.
        client_message_id: ClientMessageId,
    },
    /// Snapshot replacement committed with the pre-fetch head, preserving pending sends.
    SnapshotApplied {
        /// Event head captured before the snapshot was fetched.
        head: EventSeq,
    },
}

/// Ordered effect port. Message bodies intentionally have no Debug implementation.
#[derive(Clone, PartialEq, Eq)]
pub enum Action {
    /// Wrap SyncHello in an envelope using relay_protocol::PROTOCOL_VERSION.
    SendHello {
        /// Durable cursor the server should resume from.
        cursor: EventSeq,
    },
    /// Apply idempotently with the cursor in ONE transaction; report its completion.
    ApplyBatch {
        /// Events to store, in ascending event sequence.
        events: Vec<Event>,
        /// Cursor to commit with those events.
        new_cursor: EventSeq,
    },
    /// Acknowledge delivery so the server may advance its per-device cursor.
    SendAck {
        /// Cursor now durably applied on this device.
        cursor: EventSeq,
    },
    /// Transmit one queued send with its idempotency key.
    SendMessage {
        /// Idempotency key of the queued send.
        client_message_id: ClientMessageId,
        /// Conversation to send into.
        conversation_id: ConversationId,
        /// Message text to transmit.
        body: String,
    },
    /// Resolve a queued send into the committed message the server assigned.
    MarkConfirmed {
        /// Idempotency key the acknowledgement resolves.
        client_message_id: ClientMessageId,
        /// Server message id, stable across devices.
        message_id: MessageId,
        /// Per-conversation sequence number assigned by the server.
        sequence_number: SequenceNumber,
    },
    /// Mark a queued send as failed with its catalog code, keeping it for recovery.
    MarkFailed {
        /// Idempotency key the failure resolves.
        client_message_id: ClientMessageId,
        /// Stable machine-readable failure code.
        code: ErrorCode,
    },
    /// Replace local state from a snapshot after `sync.reset_required`.
    ResetSnapshot,
    /// Keep the transport open but send nothing until `retry_after_ms` has elapsed, then
    /// report [`Input::SendsResumed`]; queued sends then go one at a time (PRO-018).
    PauseSends {
        /// Server-requested minimum wait in milliseconds before the next send.
        retry_after_ms: u64,
    },
    /// Close the old transport; honor this minimum delay before connecting again.
    Reconnect {
        /// Server-requested delay in milliseconds; `None` uses the default backoff.
        retry_after_ms: Option<u64>,
    },
}
