#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use uuid::Uuid;

    #[test]
    fn content_and_body_validation() {
        assert_eq!(
            ContentType::parse("text/plain").unwrap(),
            ContentType::TextPlain
        );
        assert!(ContentType::parse("text/html").is_err());
        assert!(MessageBody::new("x".repeat(relay_protocol::limits::MAX_BODY_BYTES)).is_ok());
        assert!(
            MessageBody::new("é".repeat(relay_protocol::limits::MAX_BODY_BYTES / 2 + 1)).is_err()
        );
        assert!(!format!("{:?}", MessageBody::new("private".into()).unwrap()).contains("private"));
    }

    #[test]
    fn payload_identity_uses_conversation_content_type_and_body() {
        let new = NewMessage {
            id: MessageId(Uuid::from_u128(1)),
            conversation_id: ConversationId(Uuid::from_u128(2)),
            sender_id: UserId(Uuid::from_u128(3)),
            sender_device_id: DeviceId(Uuid::from_u128(4)),
            client_message_id: ClientMessageId(Uuid::from_u128(5)),
            content_type: ContentType::TextPlain,
            body: MessageBody::new("hello".into()).unwrap(),
        };
        let stored = StoredMessage {
            id: new.id,
            conversation_id: new.conversation_id,
            sender_id: new.sender_id,
            sender_device_id: Some(new.sender_device_id),
            client_message_id: new.client_message_id,
            content_type: new.content_type,
            body: new.body.clone(),
            sequence_number: SequenceNumber(1),
            created_at: time::OffsetDateTime::UNIX_EPOCH,
            parked_at: None,
            author_deleted: false,
        };
        assert!(stored.same_payload(&new));
        let mut changed = new.clone();
        changed.conversation_id = ConversationId(Uuid::from_u128(9));
        assert!(!stored.same_payload(&changed));
        changed = new.clone();
        changed.body = MessageBody::new("different".into()).unwrap();
        assert!(!stored.same_payload(&changed));
    }
}
use super::MessagingError;
use relay_domain::{ClientMessageId, ConversationId, DeviceId, MessageId, SequenceNumber, UserId};
use std::fmt;
use time::OffsetDateTime;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ContentType {
    TextPlain,
}
impl ContentType {
    pub fn parse(value: &str) -> Result<Self, MessagingError> {
        match value {
            "text/plain" => Ok(Self::TextPlain),
            _ => Err(MessagingError::InvalidContentType),
        }
    }
    pub fn as_str(self) -> &'static str {
        "text/plain"
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct MessageBody(String);
impl MessageBody {
    pub fn new(value: String) -> Result<Self, MessagingError> {
        if value.len() > relay_protocol::limits::MAX_BODY_BYTES {
            return Err(MessagingError::BodyTooLarge);
        }
        Ok(Self(value))
    }
    pub fn as_str(&self) -> &str {
        &self.0
    }
}
impl fmt::Debug for MessageBody {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("MessageBody(REDACTED)")
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewMessage {
    pub id: MessageId,
    pub conversation_id: ConversationId,
    pub sender_id: UserId,
    pub sender_device_id: DeviceId,
    pub client_message_id: ClientMessageId,
    pub content_type: ContentType,
    pub body: MessageBody,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredMessage {
    pub id: MessageId,
    pub conversation_id: ConversationId,
    pub sender_id: UserId,
    pub sender_device_id: Option<DeviceId>,
    pub client_message_id: ClientMessageId,
    pub content_type: ContentType,
    pub body: MessageBody,
    pub sequence_number: SequenceNumber,
    pub created_at: OffsetDateTime,
    pub parked_at: Option<OffsetDateTime>,
    pub author_deleted: bool,
}
impl StoredMessage {
    pub fn same_payload(&self, other: &NewMessage) -> bool {
        self.conversation_id == other.conversation_id
            && self.content_type == other.content_type
            && self.body == other.body
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HistoryPage {
    pub messages: Vec<StoredMessage>,
    pub next_before: Option<SequenceNumber>,
}
