use super::ConversationsError;
use relay_domain::{ConversationId, UserId};
use time::OffsetDateTime;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DirectKey(String);
impl DirectKey {
    pub fn new(a: UserId, b: UserId) -> Result<Self, ConversationsError> {
        if a == b {
            return Err(ConversationsError::SelfPair);
        }
        let mut ids = [a.0.to_string(), b.0.to_string()];
        ids.sort();
        Ok(Self(format!("{}:{}", ids[0], ids[1])))
    }
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConversationKind {
    Direct,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Conversation {
    pub id: ConversationId,
    pub kind: ConversationKind,
    pub direct_key: DirectKey,
    pub created_at: OffsetDateTime,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConversationSummary {
    pub id: ConversationId,
    pub peer_user_id: UserId,
    pub peer_handle: String,
    pub activity_at: OffsetDateTime,
    pub last_sequence: i64,
    pub last_read_sequence: Option<i64>,
    pub peer_delivered_sequence: Option<i64>,
    pub peer_read_sequence: Option<i64>,
    pub blocked_by_me: bool,
    pub ended_by_me: bool,
    pub created_at: OffsetDateTime,
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::DirectKey;
    use relay_domain::UserId;
    use uuid::Uuid;

    #[test]
    fn direct_key_is_canonical_and_rejects_self() {
        let a = UserId(Uuid::from_u128(1));
        let b = UserId(Uuid::from_u128(2));
        let key = DirectKey::new(a, b).unwrap();
        assert_eq!(key, DirectKey::new(b, a).unwrap());
        assert_eq!(
            key.as_str(),
            "00000000-0000-0000-0000-000000000001:00000000-0000-0000-0000-000000000002"
        );
        assert!(DirectKey::new(a, a).is_err());
    }
}

/// Inclusive key of the first unreturned row (ADR-027 §3).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ConversationCursor {
    pub activity_at: OffsetDateTime,
    pub conversation_id: ConversationId,
}
impl ConversationCursor {
    pub fn encode(self) -> String {
        use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
        URL_SAFE_NO_PAD.encode(format!(
            "{}:{}",
            self.activity_at.unix_timestamp_nanos(),
            self.conversation_id
        ))
    }
    pub fn decode(value: &str) -> Result<Self, ConversationsError> {
        use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
        let invalid = ConversationsError::InvalidRequest;
        if value.len() > 128 {
            return Err(invalid);
        }
        let bytes = URL_SAFE_NO_PAD.decode(value).map_err(|_| invalid)?;
        let text = std::str::from_utf8(&bytes).map_err(|_| invalid)?;
        let (at, id) = text.split_once(':').ok_or(invalid)?;
        Ok(Self {
            activity_at: OffsetDateTime::from_unix_timestamp_nanos(
                at.parse().map_err(|_| invalid)?,
            )
            .map_err(|_| invalid)?,
            conversation_id: ConversationId(id.parse().map_err(|_| invalid)?),
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConversationPage {
    pub conversations: Vec<ConversationSummary>,
    pub next_cursor: Option<ConversationCursor>,
}
