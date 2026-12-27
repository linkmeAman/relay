use super::ConversationsError;
use relay_domain::{ConversationId, UserId};
// `sqlx::types::Uuid` re-exports `uuid::Uuid`; it is not a DB type (SOL-031).
use sqlx::types::Uuid;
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
    pub peer_deleted: bool,
    pub activity_at: OffsetDateTime,
    pub last_sequence: i64,
    pub last_read_sequence: Option<i64>,
    pub peer_delivered_sequence: Option<i64>,
    pub peer_read_sequence: Option<i64>,
    pub blocked_by_me: bool,
    pub ended_by_me: bool,
    pub created_at: OffsetDateTime,
}

fn encode_cursor(prefix: &str, at: OffsetDateTime, id: Uuid) -> String {
    use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
    URL_SAFE_NO_PAD.encode(format!("{prefix}{}:{}", at.unix_timestamp_nanos(), id))
}

fn decode_cursor(value: &str, prefix: &str) -> Result<(OffsetDateTime, Uuid), ConversationsError> {
    use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
    let invalid = ConversationsError::InvalidRequest;
    if value.len() > 128 {
        return Err(invalid);
    }
    let bytes = URL_SAFE_NO_PAD.decode(value).map_err(|_| invalid)?;
    let text = std::str::from_utf8(&bytes).map_err(|_| invalid)?;
    let rest = text.strip_prefix(prefix).ok_or(invalid)?;
    let (at, id) = rest.split_once(':').ok_or(invalid)?;
    let at = OffsetDateTime::from_unix_timestamp_nanos(at.parse().map_err(|_| invalid)?)
        .map_err(|_| invalid)?;
    if at < OffsetDateTime::UNIX_EPOCH {
        return Err(invalid);
    }
    Ok((at, id.parse().map_err(|_| invalid)?))
}

/// Inclusive key of the first unreturned row (ADR-027 §3).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ConversationCursor {
    pub activity_at: OffsetDateTime,
    pub conversation_id: ConversationId,
}
impl ConversationCursor {
    pub fn encode(self) -> String {
        encode_cursor("", self.activity_at, self.conversation_id.0)
    }
    pub fn decode(value: &str) -> Result<Self, ConversationsError> {
        let (activity_at, conversation_id) = decode_cursor(value, "")?;
        Ok(Self {
            activity_at,
            conversation_id: ConversationId(conversation_id),
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConversationPage {
    pub conversations: Vec<ConversationSummary>,
    pub next_cursor: Option<ConversationCursor>,
}

/// Inclusive key of the first unreturned blocked person (`ADR-063`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BlockedPersonCursor {
    pub created_at: OffsetDateTime,
    pub user_id: UserId,
}
impl BlockedPersonCursor {
    const PREFIX: &str = "blocked:";

    pub fn encode(self) -> String {
        encode_cursor(Self::PREFIX, self.created_at, self.user_id.0)
    }
    pub fn decode(value: &str) -> Result<Self, ConversationsError> {
        let (created_at, user_id) = decode_cursor(value, Self::PREFIX)?;
        Ok(Self {
            created_at,
            user_id: UserId(user_id),
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BlockedPerson {
    pub user_id: UserId,
    pub handle: String,
    pub name_hidden: bool,
    pub created_at: OffsetDateTime,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BlockedPeoplePage {
    pub people: Vec<BlockedPerson>,
    pub next_cursor: Option<BlockedPersonCursor>,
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

    #[test]
    fn cursors_round_trip_and_reject_cross_endpoint_or_oversize() {
        use super::{BlockedPersonCursor, ConversationCursor};
        use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
        use time::OffsetDateTime;

        let conv = ConversationCursor {
            activity_at: OffsetDateTime::UNIX_EPOCH,
            conversation_id: relay_domain::ConversationId(Uuid::from_u128(1)),
        };
        // Literal cursor produced by ConversationCursor::encode on origin/main.
        const LEGACY_CONVERSATION_CURSOR: &str =
            "MDowMDAwMDAwMC0wMDAwLTAwMDAtMDAwMC0wMDAwMDAwMDAwMDE";
        let blocked = BlockedPersonCursor {
            created_at: OffsetDateTime::UNIX_EPOCH,
            user_id: UserId(Uuid::from_u128(2)),
        };
        assert_eq!(conv.encode(), LEGACY_CONVERSATION_CURSOR);
        assert_eq!(
            ConversationCursor::decode(LEGACY_CONVERSATION_CURSOR).unwrap(),
            conv
        );
        assert_eq!(ConversationCursor::decode(&conv.encode()).unwrap(), conv);
        assert_eq!(
            BlockedPersonCursor::decode(&blocked.encode()).unwrap(),
            blocked
        );
        for pre_epoch in [
            "-377705116800000000000:019b0000-0000-7000-8000-000000000001",
            "-1:00000000-0000-0000-0000-000000000001",
        ] {
            assert_eq!(
                ConversationCursor::decode(&URL_SAFE_NO_PAD.encode(pre_epoch)),
                Err(super::ConversationsError::InvalidRequest)
            );
            assert_eq!(
                BlockedPersonCursor::decode(
                    &URL_SAFE_NO_PAD.encode(format!("blocked:{pre_epoch}"))
                ),
                Err(super::ConversationsError::InvalidRequest)
            );
        }
        assert_eq!(
            BlockedPersonCursor::decode(&conv.encode()),
            Err(super::ConversationsError::InvalidRequest)
        );
        assert_eq!(
            ConversationCursor::decode(&blocked.encode()),
            Err(super::ConversationsError::InvalidRequest)
        );
        assert_eq!(
            BlockedPersonCursor::decode(&"a".repeat(129)),
            Err(super::ConversationsError::InvalidRequest)
        );
        assert_eq!(
            BlockedPersonCursor::decode(&URL_SAFE_NO_PAD.encode([0xff, 0xfe])),
            Err(super::ConversationsError::InvalidRequest)
        );
    }
}
