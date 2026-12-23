//! PostgreSQL conversation repository (ARC-022, BE-035).
use crate::{
    infrastructure::postgres::{PgTx, failure::storage_error},
    modules::{
        conversations::{
            Conversation, ConversationKind, ConversationRepository, ConversationSummary,
            CreateDirectError, DirectKey,
        },
        uow::StorageError,
    },
};
use relay_domain::{ConversationId, SequenceNumber, UserId};

#[derive(Clone, Copy, Default)]
pub struct PgConversationRepository;

impl ConversationRepository<PgTx> for PgConversationRepository {
    async fn next_sequence(
        &self,
        tx: &mut PgTx,
        conversation: ConversationId,
    ) -> Result<SequenceNumber, StorageError> {
        let row = sqlx::query!(r#"UPDATE conversation_counters SET last_sequence = last_sequence + 1 WHERE conversation_id = $1 RETURNING last_sequence"#, conversation.0)
            .fetch_one(&mut **tx).await.map_err(storage_error("conversations.next_sequence"))?;
        Ok(SequenceNumber(
            row.last_sequence.try_into().map_err(|_| StorageError)?,
        ))
    }
    async fn find_direct(
        &self,
        tx: &mut PgTx,
        key: &DirectKey,
    ) -> Result<Option<Conversation>, StorageError> {
        let row = sqlx::query!(
            r#"SELECT id, created_at FROM conversations WHERE direct_key = $1 AND kind = 'direct'"#,
            key.as_str()
        )
        .fetch_optional(&mut **tx)
        .await
        .map_err(storage_error("conversations.find_direct"))?;
        Ok(row.map(|row| Conversation {
            id: ConversationId(row.id),
            kind: ConversationKind::Direct,
            direct_key: key.clone(),
            created_at: row.created_at,
        }))
    }
    async fn create_direct(
        &self,
        tx: &mut PgTx,
        id: ConversationId,
        key: &DirectKey,
        a: UserId,
        b: UserId,
    ) -> Result<Conversation, CreateDirectError> {
        let row = sqlx::query!(r#"INSERT INTO conversations (id, kind, direct_key) VALUES ($1, 'direct', $2) ON CONFLICT (direct_key) DO NOTHING RETURNING created_at"#, id.0, key.as_str())
            .fetch_optional(&mut **tx).await.map_err(storage_error("conversations.create_direct"))?
            .ok_or(CreateDirectError::AlreadyExists)?;
        sqlx::query!(
            r#"INSERT INTO conversation_counters (conversation_id) VALUES ($1)"#,
            id.0
        )
        .execute(&mut **tx)
        .await
        .map_err(storage_error("conversations.create_counter"))?;
        sqlx::query!(r#"INSERT INTO conversation_members (conversation_id, user_id) VALUES ($1, $2), ($1, $3)"#, id.0, a.0, b.0)
            .execute(&mut **tx).await.map_err(storage_error("conversations.create_members"))?;
        Ok(Conversation {
            id,
            kind: ConversationKind::Direct,
            direct_key: key.clone(),
            created_at: row.created_at,
        })
    }
    async fn members(
        &self,
        tx: &mut PgTx,
        id: ConversationId,
    ) -> Result<Vec<UserId>, StorageError> {
        let rows = sqlx::query!(r#"SELECT user_id FROM conversation_members WHERE conversation_id = $1 ORDER BY user_id"#, id.0)
            .fetch_all(&mut **tx).await.map_err(storage_error("conversations.members"))?;
        Ok(rows.into_iter().map(|row| UserId(row.user_id)).collect())
    }
    async fn is_member(
        &self,
        tx: &mut PgTx,
        id: ConversationId,
        user: UserId,
    ) -> Result<bool, StorageError> {
        let row = sqlx::query!(r#"SELECT EXISTS(SELECT 1 FROM conversation_members WHERE conversation_id = $1 AND user_id = $2) AS "exists!""#, id.0, user.0)
            .fetch_one(&mut **tx).await.map_err(storage_error("conversations.is_member"))?;
        Ok(row.exists)
    }
    async fn list_for_user(
        &self,
        tx: &mut PgTx,
        user: UserId,
        limit: i64,
    ) -> Result<Vec<ConversationSummary>, StorageError> {
        use crate::modules::conversations::ConversationListing;
        let limit = usize::try_from(limit).map_err(|_| StorageError)?;
        self.page_for_user(tx, user, limit, None).await
    }
}

use crate::modules::conversations::{ConversationCursor, ConversationListing};

impl PgConversationRepository {
    async fn summaries(
        &self,
        tx: &mut PgTx,
        user: UserId,
        limit: usize,
        cursor: Option<ConversationCursor>,
        id: Option<ConversationId>,
    ) -> Result<Vec<ConversationSummary>, StorageError> {
        if !(1..=101).contains(&limit) {
            return Err(StorageError);
        }
        let activity_at = cursor.map(|key| key.activity_at);
        let cursor_id = cursor.map(|key| key.conversation_id.0);
        let id = id.map(|id| id.0);
        let limit = i64::try_from(limit).map_err(|_| StorageError)?;
        let rows = sqlx::query!(
            r#"
            SELECT c.id, peer.user_id AS peer_user_id, u.handle AS peer_handle,
                   cc.last_sequence,
                   own.last_read_sequence,
                   peer.last_delivered_sequence AS peer_delivered_sequence,
                   peer.last_read_sequence AS peer_read_sequence,
                   c.created_at,
                   COALESCE(latest.created_at, c.created_at) AS "activity_at!"
            FROM conversations c
            JOIN conversation_members own ON own.conversation_id = c.id AND own.user_id = $1
            JOIN conversation_members peer ON peer.conversation_id = c.id AND peer.user_id <> $1
            JOIN users u ON u.id = peer.user_id
            JOIN conversation_counters cc ON cc.conversation_id = c.id
            LEFT JOIN LATERAL (
                SELECT created_at FROM messages WHERE conversation_id = c.id
                ORDER BY sequence_number DESC LIMIT 1
            ) latest ON true
            WHERE c.kind = 'direct' AND ($5::uuid IS NULL OR c.id = $5)
              AND ($3::timestamptz IS NULL OR
                   (COALESCE(latest.created_at, c.created_at), c.id) <= ($3, $4::uuid))
            ORDER BY COALESCE(latest.created_at, c.created_at) DESC, c.id DESC
            LIMIT $2
        "#,
            user.0,
            limit,
            activity_at,
            cursor_id,
            id
        )
        .fetch_all(&mut **tx)
        .await
        .map_err(storage_error("conversations.summaries"))?;
        Ok(rows
            .into_iter()
            .map(|row| ConversationSummary {
                id: ConversationId(row.id),
                peer_user_id: UserId(row.peer_user_id),
                peer_handle: row.peer_handle,
                last_sequence: row.last_sequence,
                last_read_sequence: Some(row.last_read_sequence),
                peer_delivered_sequence: Some(row.peer_delivered_sequence),
                peer_read_sequence: Some(row.peer_read_sequence),
                created_at: row.created_at,
                activity_at: row.activity_at,
            })
            .collect())
    }
}
impl ConversationListing<PgTx> for PgConversationRepository {
    async fn page_for_user(
        &self,
        tx: &mut PgTx,
        user: UserId,
        limit: usize,
        cursor: Option<ConversationCursor>,
    ) -> Result<Vec<ConversationSummary>, StorageError> {
        self.summaries(tx, user, limit, cursor, None).await
    }
    async fn summary(
        &self,
        tx: &mut PgTx,
        id: ConversationId,
        user: UserId,
    ) -> Result<Option<ConversationSummary>, StorageError> {
        Ok(self.summaries(tx, user, 1, None, Some(id)).await?.pop())
    }
}
