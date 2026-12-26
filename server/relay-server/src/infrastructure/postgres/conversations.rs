//! PostgreSQL conversation repository (ARC-022, BE-035).
use crate::modules::conversations::{CleanupConversations, RemainingNotices};
use crate::{
    infrastructure::postgres::{PgTx, failure::storage_error},
    modules::{
        conversations::{
            AdvancingMember, Conversation, ConversationDeliveryRepository, ConversationKind,
            ConversationReadRepository, ConversationRepository, ConversationSummary,
            CreateDirectError, DirectKey,
        },
        uow::StorageError,
    },
};
use relay_domain::{ConversationId, EventSeq, SequenceNumber, UserId};

#[derive(Clone, Copy, Default)]
pub struct PgConversationRepository;

impl CleanupConversations<PgTx> for PgConversationRepository {
    async fn cleanup_members(
        &self,
        tx: &mut PgTx,
        chat: ConversationId,
    ) -> Result<Vec<UserId>, StorageError> {
        self.members(tx, chat).await
    }

    async fn lock_cleanup_chat(
        &self,
        tx: &mut PgTx,
        chat: ConversationId,
    ) -> Result<Option<SequenceNumber>, StorageError> {
        let row = sqlx::query!("SELECT last_sequence FROM conversation_counters WHERE conversation_id = $1 FOR NO KEY UPDATE", chat.0)
            .fetch_one(&mut **tx).await.map_err(storage_error("conversations.cleanup_counter"))?;
        sqlx::query!("SELECT user_id FROM conversation_members WHERE conversation_id = $1 ORDER BY user_id FOR UPDATE", chat.0)
            .fetch_all(&mut **tx).await.map_err(storage_error("conversations.cleanup_lock_members"))?;
        let head = u64::try_from(row.last_sequence).map_err(|_| StorageError)?;
        Ok((head != 0).then_some(SequenceNumber(head)))
    }

    async fn next_cleanup_chats(
        &self,
        tx: &mut PgTx,
        author: UserId,
        after: Option<ConversationId>,
        limit: usize,
    ) -> Result<Vec<ConversationId>, StorageError> {
        let after = after.map(|id| id.0);
        let limit = i64::try_from(limit).map_err(|_| StorageError)?;
        // Uses conversation_members_user_conv_idx, messages' (conversation_id, sequence_number)
        // unique index, and user_events' (user_id, event_seq) primary key. Events pruned after
        // 30 days do not matter: the cleanup job finishes long before then.
        let rows = sqlx::query!(r#"SELECT own.conversation_id FROM conversation_members own
            WHERE own.user_id = $1 AND ($2::uuid IS NULL OR own.conversation_id > $2)
              AND (EXISTS (SELECT 1 FROM messages m WHERE m.conversation_id = own.conversation_id
                    AND m.sender_id = $1 AND (m.parked_at IS NULL OR m.sender_device_id IS NOT NULL))
                OR EXISTS (SELECT 1 FROM conversation_members peer JOIN users u ON u.id = peer.user_id
                    WHERE peer.conversation_id = own.conversation_id AND peer.user_id <> $1 AND u.deleted_at IS NULL
                      AND NOT EXISTS (SELECT 1 FROM user_events e WHERE e.user_id = peer.user_id
                        AND e.conversation_id = own.conversation_id AND e.event_type = 'message.parked' AND e.actor_id = $1 AND e.message_id IS NULL)))
            ORDER BY own.conversation_id LIMIT $3"#, author.0, after, limit)
            .fetch_all(&mut **tx).await.map_err(storage_error("conversations.cleanup_next"))?;
        Ok(rows
            .into_iter()
            .map(|row| ConversationId(row.conversation_id))
            .collect())
    }
}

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
                   (u.deleted_at IS NOT NULL) AS "peer_deleted!",
                   cc.last_sequence,
                   own.last_read_sequence,
                   CASE WHEN frozen.from_user IS NOT NULL THEN COALESCE(frozen.frozen_delivered_sequence, 0)
                        ELSE peer.last_delivered_sequence END AS "peer_delivered_sequence!",
                   CASE WHEN frozen.from_user IS NOT NULL THEN COALESCE(frozen.frozen_read_sequence, 0)
                        ELSE peer.last_read_sequence END AS "peer_read_sequence!",
                   EXISTS(SELECT 1 FROM contact_stops s WHERE s.from_user = $1 AND s.to_user = peer.user_id AND s.reason = 'block') AS "blocked_by_me!",
                   EXISTS(SELECT 1 FROM contact_stops s WHERE s.from_user = $1 AND s.to_user = peer.user_id AND s.reason = 'ended') AS "ended_by_me!",
                   c.created_at,
                   COALESCE(latest.created_at, c.created_at) AS "activity_at!"
            FROM conversations c
            JOIN conversation_members own ON own.conversation_id = c.id AND own.user_id = $1
            JOIN conversation_members peer ON peer.conversation_id = c.id AND peer.user_id <> $1
            LEFT JOIN LATERAL (
                SELECT from_user, frozen_delivered_sequence, frozen_read_sequence
                FROM contact_stops WHERE from_user = peer.user_id AND to_user = $1
                ORDER BY reason LIMIT 1
            ) frozen ON true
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
                peer_deleted: row.peer_deleted,
                last_sequence: row.last_sequence,
                last_read_sequence: Some(row.last_read_sequence),
                peer_delivered_sequence: Some(row.peer_delivered_sequence),
                peer_read_sequence: Some(row.peer_read_sequence),
                blocked_by_me: row.blocked_by_me,
                ended_by_me: row.ended_by_me,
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

impl ConversationDeliveryRepository<PgTx> for PgConversationRepository {
    async fn lock_advancing_members(
        &self,
        tx: &mut PgTx,
        user_id: UserId,
        conversation_ids: &[ConversationId],
        cursor: EventSeq,
    ) -> Result<Vec<AdvancingMember>, StorageError> {
        if conversation_ids.is_empty() {
            return Ok(Vec::new());
        }
        let ids: Vec<sqlx::types::Uuid> = conversation_ids.iter().map(|c| c.0).collect();
        let cursor = i64::try_from(cursor.0).map_err(|_| StorageError)?;
        let rows = sqlx::query!(
            r#"
            WITH next_above AS MATERIALIZED (
                SELECT ue.conversation_id, MIN(ue.sequence_number) AS min_seq
                FROM user_events ue
                WHERE ue.user_id = $1
                  AND ue.event_seq > $3
                  AND ue.event_type = 'message.new'
                  AND ue.conversation_id IS NOT NULL
                  AND ue.sequence_number IS NOT NULL
                GROUP BY ue.conversation_id
            )
            SELECT cm.conversation_id, cm.last_delivered_sequence
            FROM conversation_members cm
            JOIN conversation_counters cc ON cc.conversation_id = cm.conversation_id
            LEFT JOIN next_above na ON na.conversation_id = cm.conversation_id
            WHERE cm.user_id = $1
              AND cm.conversation_id = ANY($2)
              AND COALESCE(na.min_seq - 1, cc.last_sequence) > cm.last_delivered_sequence
            ORDER BY cm.conversation_id ASC
            FOR UPDATE OF cm
            "#,
            user_id.0,
            &ids,
            cursor,
        )
        .fetch_all(&mut **tx)
        .await
        .map_err(storage_error("conversations.lock_advancing_members"))?;

        rows.into_iter()
            .map(|row| {
                let seq = u64::try_from(row.last_delivered_sequence)
                    .map(SequenceNumber)
                    .map_err(|_| StorageError)?;
                Ok(AdvancingMember {
                    conversation_id: ConversationId(row.conversation_id),
                    last_delivered_sequence: seq,
                })
            })
            .collect()
    }

    async fn advance_delivered_sequences(
        &self,
        tx: &mut PgTx,
        user_id: UserId,
        updates: &[(ConversationId, SequenceNumber)],
    ) -> Result<(), StorageError> {
        if updates.is_empty() {
            return Ok(());
        }
        let conv_ids: Vec<sqlx::types::Uuid> = updates.iter().map(|(c, _)| c.0).collect();
        let seqs: Vec<i64> = updates
            .iter()
            .map(|(_, s)| i64::try_from(s.0).map_err(|_| StorageError))
            .collect::<Result<_, _>>()?;
        sqlx::query!(
            r#"
            UPDATE conversation_members AS cm
            SET last_delivered_sequence = GREATEST(cm.last_delivered_sequence, u.seq)
            FROM UNNEST($2::uuid[], $3::bigint[]) AS u(conversation_id, seq)
            WHERE cm.conversation_id = u.conversation_id
              AND cm.user_id = $1
            "#,
            user_id.0,
            &conv_ids,
            &seqs,
        )
        .execute(&mut **tx)
        .await
        .map_err(storage_error("conversations.advance_delivered_sequences"))?;
        Ok(())
    }
}

impl ConversationReadRepository<PgTx> for PgConversationRepository {
    async fn lock_read_cursor(
        &self,
        tx: &mut PgTx,
        conversation_id: ConversationId,
        user_id: UserId,
    ) -> Result<Option<SequenceNumber>, StorageError> {
        let seq = sqlx::query_scalar!(
            r#"
            SELECT last_read_sequence
            FROM conversation_members
            WHERE conversation_id = $1 AND user_id = $2
            FOR UPDATE
            "#,
            conversation_id.0,
            user_id.0,
        )
        .fetch_optional(&mut **tx)
        .await
        .map_err(storage_error("conversations.lock_read_cursor"))?;
        seq.map(|seq| u64::try_from(seq).map(SequenceNumber))
            .transpose()
            .map_err(|_| StorageError)
    }

    async fn has_receipt_stop(
        &self,
        tx: &mut PgTx,
        conversation_id: ConversationId,
        user_id: UserId,
    ) -> Result<bool, StorageError> {
        sqlx::query_scalar!(
            r#"SELECT EXISTS (
                SELECT 1 FROM conversation_members peer
                JOIN contact_stops s ON s.from_user = $2 AND s.to_user = peer.user_id
                WHERE peer.conversation_id = $1 AND peer.user_id <> $2
            ) AS "stopped!""#,
            conversation_id.0,
            user_id.0,
        )
        .fetch_one(&mut **tx)
        .await
        .map_err(storage_error("conversations.has_receipt_stop"))
    }

    async fn committed_head(
        &self,
        tx: &mut PgTx,
        conversation_id: ConversationId,
    ) -> Result<SequenceNumber, StorageError> {
        let head = sqlx::query_scalar!(
            r#"SELECT last_sequence FROM conversation_counters WHERE conversation_id = $1"#,
            conversation_id.0,
        )
        .fetch_one(&mut **tx)
        .await
        .map_err(storage_error("conversations.committed_head"))?;
        u64::try_from(head)
            .map(SequenceNumber)
            .map_err(|_| StorageError)
    }

    async fn advance_read_cursor(
        &self,
        tx: &mut PgTx,
        conversation_id: ConversationId,
        user_id: UserId,
        sequence: SequenceNumber,
    ) -> Result<(), StorageError> {
        let seq = i64::try_from(sequence.0).map_err(|_| StorageError)?;
        let res = sqlx::query!(
            r#"
            UPDATE conversation_members
            SET last_read_sequence = GREATEST(last_read_sequence, $3)
            WHERE conversation_id = $1 AND user_id = $2
            "#,
            conversation_id.0,
            user_id.0,
            seq,
        )
        .execute(&mut **tx)
        .await
        .map_err(storage_error("conversations.advance_read_cursor"))?;
        if res.rows_affected() != 1 {
            return Err(StorageError);
        }
        Ok(())
    }
}

impl RemainingNotices<PgTx> for PgConversationRepository {
    async fn remaining(&self, tx: &mut PgTx, user: UserId) -> Result<bool, StorageError> {
        let row = sqlx::query!(r#"SELECT EXISTS (SELECT 1 FROM conversation_members own JOIN conversation_members peer ON peer.conversation_id = own.conversation_id AND peer.user_id <> $1 JOIN users u ON u.id = peer.user_id WHERE own.user_id = $1 AND u.deleted_at IS NULL AND NOT EXISTS (SELECT 1 FROM user_events e WHERE e.user_id = peer.user_id AND e.conversation_id = own.conversation_id AND e.event_type = 'message.parked' AND e.actor_id = $1 AND e.message_id IS NULL)) AS "present!""#, user.0).fetch_one(&mut **tx).await.map_err(storage_error("removal.remaining"))?;
        Ok(row.present)
    }
}
