use relay_domain::{ClientMessageId, ConversationId, EventSeq, MessageId, SequenceNumber};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

pub mod http;

pub const PROTOCOL_VERSION: u16 = 1;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Envelope<P> {
    pub version: u16,
    #[serde(rename = "type")]
    pub frame_type: FrameType,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub request_id: Option<Uuid>,
    pub payload: P,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub enum FrameType {
    #[serde(rename = "auth.refresh")]
    AuthRefresh,
    #[serde(rename = "sync.hello")]
    SyncHello,
    #[serde(rename = "sync.caught_up")]
    SyncCaughtUp,
    #[serde(rename = "sync.reset_required")]
    SyncResetRequired,
    #[serde(rename = "sync.ack")]
    SyncAck,
    #[serde(rename = "message.send")]
    MessageSend,
    #[serde(rename = "message.accepted")]
    MessageAccepted,
    #[serde(rename = "conversation.read")]
    ConversationRead,
    #[serde(rename = "event")]
    Event,
    #[serde(rename = "presence.update")]
    PresenceUpdate,
    #[serde(rename = "error")]
    Error,
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MessageSend {
    pub client_message_id: ClientMessageId,
    pub conversation_id: ConversationId,
    pub content_type: String,
    pub body: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MessageAccepted {
    pub message_id: MessageId,
    pub conversation_id: ConversationId,
    pub sequence_number: SequenceNumber,
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Event {
    pub event_seq: EventSeq,
    pub event_type: EventType,
    pub conversation_id: ConversationId,
    pub message_id: MessageId,
    pub sequence_number: SequenceNumber,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub enum EventType {
    #[serde(rename = "message.new")]
    MessageNew,
    #[serde(rename = "message.delivered")]
    MessageDelivered,
    #[serde(rename = "message.read")]
    MessageRead,
    #[serde(rename = "conversation.created")]
    ConversationCreated,
    // ADR-022: parked deletion replaces message.deleted.
    #[serde(rename = "message.parked")]
    MessageParked,
    #[serde(rename = "message.restored")]
    MessageRestored,
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum ErrorCode {
    InvalidFrame,
    UnsupportedVersion,
    Unauthorized,
    Forbidden,
    IdempotencyConflict,
    RateLimited,
    Unavailable,
    Internal,
}

impl ErrorCode {
    pub fn retryable(self) -> bool {
        matches!(self, Self::RateLimited | Self::Unavailable | Self::Internal)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u16)]
#[non_exhaustive]
pub enum CloseCode {
    Unauthorized = 4001,
    SessionRevoked = 4002,
    ProtocolViolation = 4003,
    SlowConsumer = 4008,
    RateLimited = 4009,
    ServerDraining = 4010,
}

impl CloseCode {
    pub fn as_u16(self) -> u16 {
        self as u16
    }
}

pub mod limits {
    pub const MAX_FRAME_BYTES: usize = 65_536;
    pub const MAX_BODY_BYTES: usize = 8_192;
    pub const SYNC_PAGE_SIZE: usize = 500;
    pub const OUTBOUND_BUFFER_FRAMES: usize = 256;
    pub const MAX_ACTIVE_DEVICES: usize = 5;
    pub const FRAMES_PER_SEC: usize = 50;
    pub const FRAME_BURST: usize = 100;
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use serde::{Serialize, de::DeserializeOwned};
    use serde_json::{Value, json};

    fn round_trip<P: DeserializeOwned + Serialize>(fixture: &str) {
        let expected: Value = serde_json::from_str(fixture).unwrap();
        let frame: Envelope<P> = serde_json::from_value(expected.clone()).unwrap();
        assert_eq!(serde_json::to_value(frame).unwrap(), expected);
    }

    #[test]
    fn golden_frames_round_trip() {
        round_trip::<MessageSend>(include_str!(
            "../../../docs/protocol/fixtures/message_send.json"
        ));
        round_trip::<MessageAccepted>(include_str!(
            "../../../docs/protocol/fixtures/message_accepted.json"
        ));
        round_trip::<Event>(include_str!(
            "../../../docs/protocol/fixtures/event_message_new.json"
        ));
    }

    #[test]
    fn unknown_fields_and_event_types_are_ignored() {
        let mut frame: Value = serde_json::from_str(include_str!(
            "../../../docs/protocol/fixtures/event_message_new.json"
        ))
        .unwrap();
        frame["extra"] = json!(true);
        frame["payload"]["extra"] = json!(true);
        frame["payload"]["event_type"] = json!("future.event");
        let parsed: Envelope<Event> = serde_json::from_value(frame).unwrap();
        assert_eq!(parsed.payload.event_type, EventType::Unknown);
    }

    #[test]
    fn error_and_close_catalogs() {
        for (code, wire, retryable) in [
            (ErrorCode::InvalidFrame, "invalid_frame", false),
            (ErrorCode::UnsupportedVersion, "unsupported_version", false),
            (ErrorCode::Unauthorized, "unauthorized", false),
            (ErrorCode::Forbidden, "forbidden", false),
            (
                ErrorCode::IdempotencyConflict,
                "idempotency_conflict",
                false,
            ),
            (ErrorCode::RateLimited, "rate_limited", true),
            (ErrorCode::Unavailable, "unavailable", true),
            (ErrorCode::Internal, "internal", true),
        ] {
            assert_eq!(serde_json::to_value(code).unwrap(), json!(wire));
            assert_eq!(
                serde_json::from_value::<ErrorCode>(json!(wire)).unwrap(),
                code
            );
            assert_eq!(code.retryable(), retryable);
        }
        for (code, number) in [
            (CloseCode::Unauthorized, 4001),
            (CloseCode::SessionRevoked, 4002),
            (CloseCode::ProtocolViolation, 4003),
            (CloseCode::SlowConsumer, 4008),
            (CloseCode::RateLimited, 4009),
            (CloseCode::ServerDraining, 4010),
        ] {
            assert_eq!(code.as_u16(), number);
        }
        assert_eq!(PROTOCOL_VERSION, 1);
    }
}
