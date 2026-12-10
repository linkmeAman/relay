use relay_domain::{ClientMessageId, ConversationId, EventSeq, MessageId, SequenceNumber};
use serde::{Deserialize, Serialize};
use std::fmt;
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message_id: Option<MessageId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sequence_number: Option<SequenceNumber>,
}

/// Payload for client `auth.refresh` frames (`ADR-017`, `PRO-032`).
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuthRefresh {
    pub access_token: String,
}

impl fmt::Debug for AuthRefresh {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AuthRefresh")
            .field("access_token", &"[REDACTED]")
            .finish()
    }
}

/// Payload for client `sync.hello` frames (`ADR-015`, `PRO-034`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncHello {
    pub cursor: EventSeq,
}

/// Payload for server `sync.caught_up` frames (`ADR-015`, `PRO-035`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncCaughtUp {
    pub head: EventSeq,
}

/// Payload for server `sync.reset_required` frames (`ADR-015`, `ADR-029`, `PRO-038`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct SyncResetRequired {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub head: Option<EventSeq>,
}

/// Payload for client `sync.ack` frames (`ADR-015`, `ADR-016`, `PRO-036`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncAck {
    pub cursor: EventSeq,
}

/// Payload for client `conversation.read` frames (`ADR-016`, `PRO-040`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConversationRead {
    pub conversation_id: ConversationId,
    pub last_read_sequence: SequenceNumber,
}

/// Payload for server `error` frames (`PRO-017`, `BE-046`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ErrorFrame {
    pub code: ErrorCode,
    pub message: String,
    pub retryable: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub retry_after_ms: Option<u64>,
}

impl ErrorFrame {
    /// Construct a catalog error frame with `retryable` derived from `code`.
    pub fn new(code: ErrorCode, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            retryable: code.retryable(),
            retry_after_ms: None,
        }
    }

    /// Construct a `rate_limited` error frame with the required `retry_after_ms` hint (`PRO-017`).
    pub fn rate_limited(message: impl Into<String>, retry_after_ms: u64) -> Self {
        Self {
            code: ErrorCode::RateLimited,
            message: message.into(),
            retryable: true,
            retry_after_ms: Some(retry_after_ms),
        }
    }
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
    fn conversation_created_event_round_trips() {
        round_trip::<Event>(include_str!(
            "../../../docs/protocol/fixtures/ws/event_conversation_created.json"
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

    #[test]
    fn ws_close_codes_match_protocol_table() {
        // 05_protocol.md Close Codes table; no wildcard arm, so a new variant fails to compile.
        fn from_table(code: CloseCode) -> u16 {
            match code {
                CloseCode::Unauthorized => 4001,
                CloseCode::SessionRevoked => 4002,
                CloseCode::ProtocolViolation => 4003,
                CloseCode::SlowConsumer => 4008,
                CloseCode::RateLimited => 4009,
                CloseCode::ServerDraining => 4010,
            }
        }

        let all = [
            CloseCode::Unauthorized,
            CloseCode::SessionRevoked,
            CloseCode::ProtocolViolation,
            CloseCode::SlowConsumer,
            CloseCode::RateLimited,
            CloseCode::ServerDraining,
        ];
        let mut seen = std::collections::BTreeSet::new();
        for code in all {
            let number = code.as_u16();
            assert_eq!(number, from_table(code));
            assert!(matches!(number, 4001 | 4002 | 4003 | 4008 | 4009 | 4010));
            seen.insert(number);
        }
        assert_eq!(seen.len(), all.len(), "close codes must be distinct");
    }

    #[test]
    fn ws_golden_frames_round_trip() {
        round_trip::<AuthRefresh>(include_str!(
            "../../../docs/protocol/fixtures/ws/auth_refresh.json"
        ));
        round_trip::<SyncHello>(include_str!(
            "../../../docs/protocol/fixtures/ws/sync_hello.json"
        ));
        round_trip::<SyncCaughtUp>(include_str!(
            "../../../docs/protocol/fixtures/ws/sync_caught_up.json"
        ));
        round_trip::<SyncResetRequired>(include_str!(
            "../../../docs/protocol/fixtures/ws/sync_reset_required.json"
        ));
        round_trip::<SyncAck>(include_str!(
            "../../../docs/protocol/fixtures/ws/sync_ack.json"
        ));
        round_trip::<ConversationRead>(include_str!(
            "../../../docs/protocol/fixtures/ws/conversation_read.json"
        ));
        round_trip::<ErrorFrame>(include_str!(
            "../../../docs/protocol/fixtures/ws/error_rate_limited.json"
        ));
        round_trip::<ErrorFrame>(include_str!(
            "../../../docs/protocol/fixtures/ws/error_invalid_frame.json"
        ));
        // Intentionally version 2: the version-compatibility fixture for a
        // future server's `unsupported_version` error (`PRO-016`, `TST-012`).
        // The payload shape still round-trips through `ErrorFrame`.
        round_trip::<ErrorFrame>(include_str!(
            "../../../docs/protocol/fixtures/ws/error_unsupported_version.json"
        ));
    }

    #[test]
    fn protocol_forward_compat_ws_tolerant_readers_ignore_unknown_fields_and_unknown_frame_types() {
        let mut hello: Value = serde_json::from_str(include_str!(
            "../../../docs/protocol/fixtures/ws/sync_hello.json"
        ))
        .unwrap();
        hello["extra"] = json!(1);
        hello["payload"]["extra_field"] = json!("ignored");
        let parsed: Envelope<SyncHello> = serde_json::from_value(hello).unwrap();
        assert_eq!(parsed.payload.cursor, EventSeq(1000));

        let unknown_frame = json!({
            "version": 1,
            "type": "future.frame",
            "payload": { "anything": [1, 2, 3] }
        });
        let parsed_unknown: Envelope<Value> = serde_json::from_value(unknown_frame).unwrap();
        assert_eq!(parsed_unknown.frame_type, FrameType::Unknown);
    }

    #[test]
    fn auth_refresh_debug_redacts_access_token() {
        let frame = AuthRefresh {
            access_token: "super-secret-paseto-token".into(),
        };
        let rendered = format!("{frame:?}");
        assert!(!rendered.contains("super-secret-paseto-token"));
        assert!(rendered.contains("[REDACTED]"));
    }

    #[test]
    fn error_frame_constructors_match_catalog_retryable() {
        let non_retryable = ErrorFrame::new(ErrorCode::Forbidden, "not a member");
        assert!(!non_retryable.retryable);
        assert_eq!(non_retryable.retry_after_ms, None);

        let limited = ErrorFrame::rate_limited("slow down", 2500);
        assert_eq!(limited.code, ErrorCode::RateLimited);
        assert!(limited.retryable);
        assert_eq!(limited.retry_after_ms, Some(2500));
    }

    #[test]
    fn sync_reset_required_head_golden_roundtrip() {
        round_trip::<SyncResetRequired>(include_str!(
            "../../../docs/protocol/fixtures/ws/sync_reset_required_with_head.json"
        ));

        let legacy: SyncResetRequired = serde_json::from_value(json!({})).unwrap();
        assert_eq!(legacy, SyncResetRequired { head: None });
        assert_eq!(serde_json::to_value(legacy).unwrap(), json!({}));

        let null_head: SyncResetRequired = serde_json::from_value(json!({ "head": null })).unwrap();
        assert_eq!(null_head, SyncResetRequired { head: None });

        let zero_head: SyncResetRequired = serde_json::from_value(json!({ "head": 0 })).unwrap();
        assert_eq!(
            zero_head,
            SyncResetRequired {
                head: Some(EventSeq(0))
            }
        );
        assert_eq!(
            serde_json::to_value(zero_head).unwrap(),
            json!({ "head": 0 })
        );

        let mut frame: Value = serde_json::from_str(include_str!(
            "../../../docs/protocol/fixtures/ws/sync_reset_required_with_head.json"
        ))
        .unwrap();
        frame["extra_envelope"] = json!("ignored");
        frame["payload"]["extra_payload"] = json!(42);
        let parsed: Envelope<SyncResetRequired> = serde_json::from_value(frame).unwrap();
        assert_eq!(parsed.version, PROTOCOL_VERSION);
        assert_eq!(parsed.payload.head, Some(EventSeq(1017)));
    }

    #[test]
    fn sync_reset_required_n_minus_one_compatibility() {
        #[derive(Debug, Deserialize)]
        struct LegacySyncResetRequired {}

        let new_wire =
            include_str!("../../../docs/protocol/fixtures/ws/sync_reset_required_with_head.json");
        let old_decoder: Envelope<LegacySyncResetRequired> =
            serde_json::from_str(new_wire).unwrap();
        assert_eq!(old_decoder.version, PROTOCOL_VERSION);
        assert_eq!(old_decoder.frame_type, FrameType::SyncResetRequired);

        let old_wire = include_str!("../../../docs/protocol/fixtures/ws/sync_reset_required.json");
        let new_decoder: Envelope<SyncResetRequired> = serde_json::from_str(old_wire).unwrap();
        assert_eq!(new_decoder.version, PROTOCOL_VERSION);
        assert_eq!(new_decoder.frame_type, FrameType::SyncResetRequired);
        assert_eq!(new_decoder.payload, SyncResetRequired { head: None });
    }
}
