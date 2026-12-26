//! Wire contract shared by the Relay server and clients: frames, events and limits.
#![warn(missing_docs)]
use relay_domain::{ClientMessageId, ConversationId, EventSeq, MessageId, SequenceNumber, UserId};
use serde::{Deserialize, Serialize};
use std::fmt;
use uuid::Uuid;

/// HTTP endpoints of the REST surface (`ADR-027`).
pub mod http;

/// Wire types of the Memes area (`ADR-064` to `ADR-066`).
pub mod taste;

/// Version sent in every envelope; peers support `N` and `N-1` (`PRO-015`).
pub const PROTOCOL_VERSION: u16 = 1;

/// Accept the current and previous nonzero versions (PRO-015, PRO-016).
pub fn is_supported_version(version: u16) -> bool {
    supported_by(PROTOCOL_VERSION, version)
}

fn supported_by(current: u16, version: u16) -> bool {
    version > 0 && version <= current && current - version <= 1
}

#[cfg(test)]
#[test]
fn protocol_version_negotiation_window() {
    assert!(is_supported_version(PROTOCOL_VERSION));
    assert!(!is_supported_version(0));
    assert!(!is_supported_version(PROTOCOL_VERSION + 1));
    assert!(supported_by(3, 3));
    assert!(supported_by(3, 2));
    assert!(!supported_by(3, 1));
    assert!(!supported_by(1, 0));
}

/// Every WebSocket frame: version, type, optional correlation and payload.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Envelope<P> {
    /// Contract version of the sender ([`PROTOCOL_VERSION`]).
    pub version: u16,
    /// Wire frame type, serialized as `type`.
    #[serde(rename = "type")]
    pub frame_type: FrameType,
    /// Correlates a response with the client request that caused it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub request_id: Option<Uuid>,
    /// Frame-specific payload; opaque to the envelope (`PRO-009`).
    pub payload: P,
}

/// Wire frame types; unknown values decode as [`FrameType::Unknown`] (`CE-038`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub enum FrameType {
    /// Client renews the access token in band (`SEC-010`).
    #[serde(rename = "auth.refresh")]
    AuthRefresh,
    /// Client starts catch-up from a cursor (`ADR-015`).
    #[serde(rename = "sync.hello")]
    SyncHello,
    /// Server reports the head after the backlog.
    #[serde(rename = "sync.caught_up")]
    SyncCaughtUp,
    /// Server says the cursor is too old for retention.
    #[serde(rename = "sync.reset_required")]
    SyncResetRequired,
    /// Client confirms a durably applied cursor.
    #[serde(rename = "sync.ack")]
    SyncAck,
    /// Client sends one message.
    #[serde(rename = "message.send")]
    MessageSend,
    /// Server accepts one message.
    #[serde(rename = "message.accepted")]
    MessageAccepted,
    /// Client advances a read marker.
    #[serde(rename = "conversation.read")]
    ConversationRead,
    /// Server delivers one committed event.
    #[serde(rename = "event")]
    Event,
    /// Reserved presence frame; not implemented in the MVP.
    #[serde(rename = "presence.update")]
    PresenceUpdate,
    /// Server rejects a frame or send, or signals a close reason.
    #[serde(rename = "error")]
    Error,
    /// Frame type this version does not model, tolerated for compatibility.
    #[serde(other)]
    Unknown,
}

/// Client `message.send` payload.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MessageSend {
    /// Idempotency key chosen by the sender; retries reuse it.
    pub client_message_id: ClientMessageId,
    /// Conversation the message belongs to.
    pub conversation_id: ConversationId,
    /// Media type of the body, initially `text/plain`.
    pub content_type: String,
    /// Message text, opaque to routing (`SEC-034`).
    pub body: String,
}

/// Server `message.accepted` payload.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MessageAccepted {
    /// Server message UUID, stable across devices.
    pub message_id: MessageId,
    /// Conversation the message was stored in.
    pub conversation_id: ConversationId,
    /// Per-conversation sequence number assigned by the server.
    pub sequence_number: SequenceNumber,
    /// Server time of acceptance, as RFC 3339.
    pub created_at: String,
}

/// One committed event in a user's cursor stream (`ADR-015`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Event {
    /// Per-user event sequence; the sync cursor points at the last applied value.
    pub event_seq: EventSeq,
    /// What happened; unknown values stay readable for compatibility.
    pub event_type: EventType,
    /// Conversation the event belongs to.
    pub conversation_id: ConversationId,
    /// Message the event refers to, when it refers to one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message_id: Option<MessageId>,
    /// Per-conversation sequence of that message, when it has one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sequence_number: Option<SequenceNumber>,
    /// Acting user for receipt events (`message.delivered`, `message.read`), when set (`ADR-053`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub actor_id: Option<UserId>,
}

/// Payload for client `auth.refresh` frames (`ADR-017`, `PRO-032`).
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuthRefresh {
    /// Freshly issued access token; excluded from `Debug` output (`SEC-001`).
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
    /// Last event sequence this device applied; `0` replays from the start.
    pub cursor: EventSeq,
    /// Whether the client clears all stored messages of a deleted author.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub whole_author_parked: Option<bool>,
}

/// Payload for server `sync.caught_up` frames (`ADR-015`, `PRO-035`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncCaughtUp {
    /// Current head of the user's event log after the backlog.
    pub head: EventSeq,
}

/// Payload for server `sync.reset_required` frames (`ADR-015`, `ADR-029`, `PRO-038`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct SyncResetRequired {
    /// Pre-snapshot event head the replacement snapshot must start from; optional for older servers (`ADR-029`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub head: Option<EventSeq>,
}

/// Payload for client `sync.ack` frames (`ADR-015`, `ADR-016`, `PRO-036`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncAck {
    /// Cursor now durably applied on this device.
    pub cursor: EventSeq,
}

/// Payload for client `conversation.read` frames (`ADR-016`, `PRO-040`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConversationRead {
    /// Conversation whose read marker moved.
    pub conversation_id: ConversationId,
    /// Highest sequence number this device has read.
    pub last_read_sequence: SequenceNumber,
}

/// Payload for server `error` frames (`PRO-017`, `BE-046`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ErrorFrame {
    /// Catalogued code the client maps to localized text.
    pub code: ErrorCode,
    /// Diagnostic text; never contains message bodies or secrets (`SEC-001`).
    pub message: String,
    /// Whether the client may retry the same operation unchanged.
    pub retryable: bool,
    /// Required for `rate_limited`; a hint for other retryable codes.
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

/// Event kinds delivered on the cursor stream; unknown values stay readable.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub enum EventType {
    /// A message was committed to a conversation.
    #[serde(rename = "message.new")]
    MessageNew,
    /// A message reached the peer's devices (ADR-016).
    #[serde(rename = "message.delivered")]
    MessageDelivered,
    /// The peer read up to a sequence number (ADR-016).
    #[serde(rename = "message.read")]
    MessageRead,
    /// A direct conversation now exists.
    #[serde(rename = "conversation.created")]
    ConversationCreated,
    // ADR-022: parked deletion replaces message.deleted.
    /// The author's account parked, so bodies are withheld.
    #[serde(rename = "message.parked")]
    MessageParked,
    /// A parked message became readable again.
    #[serde(rename = "message.restored")]
    MessageRestored,
    /// The caller’s contact state changed.
    #[serde(rename = "contact.changed")]
    ContactChanged,
    /// Event type this version does not model, tolerated for compatibility.
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
/// Catalogued failure codes shared by WebSocket errors and HTTP error bodies.
pub enum ErrorCode {
    /// The frame or payload failed validation.
    InvalidFrame,
    /// The peer speaks a protocol version this build does not support.
    UnsupportedVersion,
    /// The presented credential is missing, expired or revoked.
    Unauthorized,
    /// The caller is authenticated but not allowed to act.
    Forbidden,
    /// The idempotency key was reused with a different payload.
    IdempotencyConflict,
    /// Too many frames or requests; `retry_after_ms` says when to retry.
    RateLimited,
    /// A dependency is temporarily unavailable (Redis, PostgreSQL, push).
    Unavailable,
    /// An unexpected server failure; details stay in server logs.
    Internal,
}

impl ErrorCode {
    /// Whether the same operation may be retried unchanged (`BE-046`).
    pub fn retryable(self) -> bool {
        matches!(self, Self::RateLimited | Self::Unavailable | Self::Internal)
    }
}

/// Application close codes; the client distinguishes them from transport errors.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u16)]
#[non_exhaustive]
pub enum CloseCode {
    /// The access token expired beyond the in-band refresh grace (`SEC-010`).
    Unauthorized = 4001,
    /// The session or device was revoked (`SEC-011`).
    SessionRevoked = 4002,
    /// This build is too old to talk to the server (`CE-043`).
    ProtocolViolation = 4003,
    /// The outbound buffer overflowed; reconnect and catch up by cursor (`BE-033`).
    SlowConsumer = 4008,
    /// The client exceeded the frame rate (`FRAMES_PER_SEC`).
    RateLimited = 4009,
    /// The server is draining; reconnect with jitter (`PRO-020`, `BE-034`).
    ServerDraining = 4010,
    /// A newer connection of this device replaced this one: stop automatic
    /// reconnect and keep the credentials (`PRO-019`, `PRO-020`, `CE-043`, ADR-040).
    ConnectionReplaced = 4012,
}

impl CloseCode {
    /// The numeric code sent in the WebSocket close frame.
    pub fn as_u16(self) -> u16 {
        self as u16
    }
}

/// Protocol limits both peers enforce; each is a `MUST` in docs 05 and 06.
pub mod limits {
    /// Largest accepted WebSocket frame, checked before parsing (`SEC-031`).
    pub const MAX_FRAME_BYTES: usize = 65_536;
    /// Largest accepted message body.
    pub const MAX_BODY_BYTES: usize = 8_192;
    /// Events per catch-up page.
    pub const SYNC_PAGE_SIZE: usize = 500;
    /// Outbound frames buffered per connection before it closes with `4008` (`BE-033`).
    pub const OUTBOUND_BUFFER_FRAMES: usize = 256;
    /// Active devices allowed per user.
    pub const MAX_ACTIVE_DEVICES: usize = 5;
    /// Sustained inbound frame rate per connection.
    pub const FRAMES_PER_SEC: usize = 50;
    /// Burst allowance above [`FRAMES_PER_SEC`].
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
    fn contact_changed_event_round_trips() {
        round_trip::<Event>(include_str!(
            "../../../docs/protocol/fixtures/ws/event_contact_changed.json"
        ));
    }

    #[test]
    fn conversation_created_event_round_trips() {
        round_trip::<Event>(include_str!(
            "../../../docs/protocol/fixtures/ws/event_conversation_created.json"
        ));
    }

    #[test]
    fn receipt_events_round_trip() {
        round_trip::<Event>(include_str!(
            "../../../docs/protocol/fixtures/ws/event_message_delivered.json"
        ));
        round_trip::<Event>(include_str!(
            "../../../docs/protocol/fixtures/ws/event_message_read.json"
        ));
    }

    #[test]
    fn parked_event_round_trips() {
        let fixture = include_str!("../../../docs/protocol/fixtures/ws/event_message_parked.json");
        round_trip::<Event>(fixture);
        let frame: Envelope<Event> = serde_json::from_str(fixture).unwrap();
        assert_eq!(frame.payload.event_type, EventType::MessageParked);
        assert_eq!(frame.payload.message_id, None);
        assert!(frame.payload.actor_id.is_some());
        assert_eq!(frame.payload.sequence_number, Some(SequenceNumber(42)));
    }

    #[test]
    fn event_actor_id_n_minus_one_and_none_omission() {
        // Older client ignores actor_id on receipt events (PRO-014).
        #[derive(Debug, Deserialize)]
        struct LegacyEvent {
            event_seq: EventSeq,
            event_type: EventType,
            conversation_id: ConversationId,
            #[serde(default)]
            message_id: Option<MessageId>,
            #[serde(default)]
            sequence_number: Option<SequenceNumber>,
        }

        let expected_conv: ConversationId = "019b0000-0000-7000-8000-000000000003".parse().unwrap();
        for (fixture, expected_seq, expected_type, has_msg) in [
            (
                include_str!("../../../docs/protocol/fixtures/ws/event_message_delivered.json"),
                EventSeq(1018),
                EventType::MessageDelivered,
                true,
            ),
            (
                include_str!("../../../docs/protocol/fixtures/ws/event_message_read.json"),
                EventSeq(1019),
                EventType::MessageRead,
                false,
            ),
        ] {
            let legacy: Envelope<LegacyEvent> = serde_json::from_str(fixture).unwrap();
            assert_eq!(legacy.version, PROTOCOL_VERSION);
            assert_eq!(legacy.payload.event_seq, expected_seq);
            assert_eq!(legacy.payload.event_type, expected_type);
            assert_eq!(legacy.payload.conversation_id, expected_conv);
            assert_eq!(legacy.payload.message_id.is_some(), has_msg);
            assert_eq!(legacy.payload.sequence_number, Some(SequenceNumber(42)));

            let mut with_extra: Value = serde_json::from_str(fixture).unwrap();
            with_extra["extra"] = json!(true);
            with_extra["payload"]["extra"] = json!("ignored");
            let parsed: Envelope<Event> = serde_json::from_value(with_extra).unwrap();
            assert!(parsed.payload.actor_id.is_some());
        }

        // New client accepts absence or null as None and omits None when serializing.
        for old_fixture in [
            include_str!("../../../docs/protocol/fixtures/event_message_new.json"),
            include_str!("../../../docs/protocol/fixtures/ws/event_conversation_created.json"),
        ] {
            let parsed: Envelope<Event> = serde_json::from_str(old_fixture).unwrap();
            assert_eq!(parsed.payload.actor_id, None);
            let serialized = serde_json::to_value(&parsed).unwrap();
            assert!(serialized["payload"].get("actor_id").is_none());
            assert_eq!(
                serialized,
                serde_json::from_str::<Value>(old_fixture).unwrap()
            );
            assert_eq!(serde_json::to_string(&parsed).unwrap(), old_fixture.trim());
        }

        let mut with_null: Value = serde_json::from_str(include_str!(
            "../../../docs/protocol/fixtures/event_message_new.json"
        ))
        .unwrap();
        with_null["payload"]["actor_id"] = Value::Null;
        let parsed_null: Envelope<Event> = serde_json::from_value(with_null).unwrap();
        assert_eq!(parsed_null.payload.actor_id, None);
        assert!(
            serde_json::to_value(&parsed_null).unwrap()["payload"]
                .get("actor_id")
                .is_none()
        );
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
            (CloseCode::ConnectionReplaced, 4012),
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
                CloseCode::ConnectionReplaced => 4012,
            }
        }

        let all = [
            CloseCode::Unauthorized,
            CloseCode::SessionRevoked,
            CloseCode::ProtocolViolation,
            CloseCode::SlowConsumer,
            CloseCode::RateLimited,
            CloseCode::ServerDraining,
            CloseCode::ConnectionReplaced,
        ];
        let mut seen = std::collections::BTreeSet::new();
        for code in all {
            let number = code.as_u16();
            assert_eq!(number, from_table(code));
            // ADR-040 added 4012 to the table; the allowed set grows by exactly that code.
            assert!(matches!(
                number,
                4001 | 4002 | 4003 | 4008 | 4009 | 4010 | 4012
            ));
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
    fn hello_capability_optional() {
        round_trip::<SyncHello>(include_str!(
            "../../../docs/protocol/fixtures/ws/sync_hello_whole_author_parked.json"
        ));
        for (value, expected) in [
            (json!({"cursor": 0}), None),
            (json!({"cursor": 0, "whole_author_parked": null}), None),
            (
                json!({"cursor": 0, "whole_author_parked": false}),
                Some(false),
            ),
            (
                json!({"cursor": 0, "whole_author_parked": true}),
                Some(true),
            ),
        ] {
            let hello: SyncHello = serde_json::from_value(value).unwrap();
            assert_eq!(hello.whole_author_parked, expected);
            let serialized = serde_json::to_value(hello).unwrap();
            assert_eq!(
                serialized.get("whole_author_parked"),
                expected.map(|value| json!(value)).as_ref()
            );
        }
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
