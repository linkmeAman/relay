//! Input and action ports for transport and atomic storage adapters.

use relay_domain::{ClientMessageId, ConversationId, EventSeq, MessageId, SequenceNumber};
use relay_protocol::{ErrorCode, ErrorFrame, Event, MessageAccepted, SyncCaughtUp};

/// Decoded transport inputs, with request correlation resolved by the caller.
#[derive(Clone, PartialEq, Eq)]
pub enum ServerFrame {
    /// The caller resolves own-message identity from the pointed-to message.
    Event {
        event: Event,
        own_client_message_id: Option<ClientMessageId>,
    },
    SyncCaughtUp(SyncCaughtUp),
    SyncResetRequired,
    MessageAccepted {
        client_message_id: ClientMessageId,
        payload: MessageAccepted,
    },
    Error {
        client_message_id: Option<ClientMessageId>,
        payload: ErrorFrame,
    },
    Unknown,
}

/// Inputs supplied by transport and atomic persistence adapters; no I/O occurs here.
#[derive(Clone, PartialEq, Eq)]
pub enum Input {
    Connected,
    Disconnected,
    Frame(ServerFrame),
    /// Already persisted; submit/reload pending rows in ascending creation order.
    LocalSend {
        client_message_id: ClientMessageId,
        conversation_id: ConversationId,
        body: String,
    },
    /// Exactly one completion for the outstanding ApplyBatch, even after disconnect.
    BatchApplied {
        up_to: EventSeq,
    },
    /// The outstanding transaction rolled back; the durable cursor is unchanged.
    BatchFailed,
    /// Snapshot replacement committed with the pre-fetch head, preserving pending sends.
    SnapshotApplied {
        head: EventSeq,
    },
}

/// Ordered effect port. Message bodies intentionally have no Debug implementation.
#[derive(Clone, PartialEq, Eq)]
pub enum Action {
    /// Wrap SyncHello in an envelope using relay_protocol::PROTOCOL_VERSION.
    SendHello {
        cursor: EventSeq,
    },
    /// Apply idempotently with the cursor in ONE transaction; report its completion.
    ApplyBatch {
        events: Vec<Event>,
        new_cursor: EventSeq,
    },
    SendAck {
        cursor: EventSeq,
    },
    SendMessage {
        client_message_id: ClientMessageId,
        conversation_id: ConversationId,
        body: String,
    },
    MarkConfirmed {
        client_message_id: ClientMessageId,
        message_id: MessageId,
        sequence_number: SequenceNumber,
    },
    MarkFailed {
        client_message_id: ClientMessageId,
        code: ErrorCode,
    },
    ResetSnapshot,
    /// Close the old transport; honor this minimum delay before connecting again.
    Reconnect {
        retry_after_ms: Option<u64>,
    },
}
