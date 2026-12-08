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
    pub last_sequence: i64,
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
