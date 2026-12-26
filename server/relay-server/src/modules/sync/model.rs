//! Sync module value types and projections (ADR-015, ARC-026, BE-013).

use std::{fmt, str::FromStr};

use relay_domain::{ConversationId, EventSeq, MessageId, SequenceNumber, UserId};
use time::OffsetDateTime;

use super::error::UnrepresentableReason;

/// Persisted `user_events.event_type` discriminants.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum EventType {
    MessageNew,
    MessageDelivered,
    MessageRead,
    MessageParked,
    ConversationCreated,
    ContactChanged,
}

impl EventType {
    /// Returns the wire/database string representation.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::MessageNew => "message.new",
            Self::MessageDelivered => "message.delivered",
            Self::MessageRead => "message.read",
            Self::MessageParked => "message.parked",
            Self::ConversationCreated => "conversation.created",
            Self::ContactChanged => "contact.changed",
        }
    }

    /// Parses a persisted event type string, rejecting unknown values.
    pub fn parse(raw: &str) -> Result<Self, UnrepresentableReason> {
        match raw {
            "message.new" => Ok(Self::MessageNew),
            "message.delivered" => Ok(Self::MessageDelivered),
            "message.read" => Ok(Self::MessageRead),
            "message.parked" => Ok(Self::MessageParked),
            "conversation.created" => Ok(Self::ConversationCreated),
            "contact.changed" => Ok(Self::ContactChanged),
            _ => Err(UnrepresentableReason::UnknownEventType),
        }
    }
}

impl fmt::Display for EventType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for EventType {
    type Err = UnrepresentableReason;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        Self::parse(value)
    }
}

/// Persisted row in `user_events` carrying entity pointers without message bodies (BE-013).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UserEvent {
    pub user_id: UserId,
    pub event_seq: EventSeq,
    pub event_type: EventType,
    pub conversation_id: ConversationId,
    pub message_id: Option<MessageId>,
    pub sequence_number: Option<SequenceNumber>,
    pub actor_id: Option<UserId>,
    pub created_at: OffsetDateTime,
}

/// Input payload for appending a new event to a user's log (seq and created_at are server-assigned).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewUserEvent {
    pub event_type: EventType,
    pub conversation_id: Option<ConversationId>,
    pub message_id: Option<MessageId>,
    pub sequence_number: Option<SequenceNumber>,
    pub actor_id: Option<UserId>,
}

/// Current head and pruned-floor boundary of a user's event log (`ADR-053`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CursorBounds {
    pub head: EventSeq,
    pub pruned_before_seq: EventSeq,
}

/// One bounded page of per-user events together with the user's current head and catch-up status.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EventPage {
    pub events: Vec<UserEvent>,
    pub head: EventSeq,
    pub caught_up: bool,
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn event_type_round_trips_parse_and_as_str() {
        for (variant, wire) in [
            (EventType::MessageNew, "message.new"),
            (EventType::MessageDelivered, "message.delivered"),
            (EventType::MessageRead, "message.read"),
            (EventType::MessageParked, "message.parked"),
            (EventType::ConversationCreated, "conversation.created"),
            (EventType::ContactChanged, "contact.changed"),
        ] {
            assert_eq!(variant.as_str(), wire);
            assert_eq!(variant.to_string(), wire);
            assert_eq!(EventType::parse(wire).unwrap(), variant);
            assert_eq!(wire.parse::<EventType>().unwrap(), variant);
        }
    }

    #[test]
    fn unknown_event_type_is_rejected_without_echoing_input() {
        let untrusted = "secret.unknown.event";
        for bad in [
            untrusted,
            "",
            "MESSAGE.NEW",
            "message.new ",
            "message.deleted",
            "future.event",
        ] {
            let err = EventType::parse(bad).unwrap_err();
            assert_eq!(err, UnrepresentableReason::UnknownEventType);
            assert_eq!(bad.parse::<EventType>().unwrap_err(), err);
            if !bad.is_empty() {
                assert!(!err.to_string().contains(bad));
                assert!(!err.as_str().contains(bad));
            }
        }
    }
}
