//! PostgreSQL implementation of `SyncRepository` (ARC-021, ARC-022, BE-012, BE-014, BE-035, BE-036).

use crate::modules::sync::{
    CleanupEvents, DeletionCounterRepository, RemainingEvents, RemovalEvents,
};

use relay_domain::{ConversationId, EventSeq, MessageId, SequenceNumber, UserId};

use crate::{
    infrastructure::postgres::{PgTx, failure::storage_error},
    modules::{
        sync::{
            CursorBounds, EventType, NewUserEvent, SyncError, SyncReceiptRepository,
            SyncRepository, UnrepresentableReason, UserEvent,
        },
        uow::StorageError,
    },
};

/// PostgreSQL-backed per-user event log repository.
#[derive(Clone, Copy, Default)]
pub struct PgSyncRepository;

impl CleanupEvents<PgTx> for PgSyncRepository {
    async fn parked_exists(
        &self,
        tx: &mut PgTx,
        recipient: UserId,
        chat: ConversationId,
        author: UserId,
    ) -> Result<bool, StorageError> {
        sqlx::query!("INSERT INTO user_event_counters (user_id) VALUES ($1) ON CONFLICT (user_id) DO NOTHING", recipient.0)
            .execute(&mut **tx).await.map_err(storage_error("sync.cleanup_counter_create"))?;
        RemovalEvents::lock_counter(self, tx, recipient).await?;
        let row = sqlx::query!(r#"SELECT EXISTS (SELECT 1 FROM user_events WHERE user_id = $1 AND conversation_id = $2 AND event_type = 'message.parked' AND actor_id = $3 AND message_id IS NULL) AS "exists!""#, recipient.0, chat.0, author.0)
            .fetch_one(&mut **tx).await.map_err(storage_error("sync.cleanup_exists"))?;
        Ok(row.exists)
    }
}

impl SyncRepository<PgTx> for PgSyncRepository {
    async fn next_event_seq(&self, tx: &mut PgTx, user: UserId) -> Result<EventSeq, SyncError> {
        let seq = sqlx::query_scalar!(
            r#"
            INSERT INTO user_event_counters (user_id, last_event_seq)
            VALUES ($1, 1)
            ON CONFLICT (user_id) DO UPDATE
            SET last_event_seq = user_event_counters.last_event_seq + 1
            RETURNING last_event_seq
            "#,
            user.0,
        )
        .fetch_one(&mut **tx)
        .await
        .map_err(storage_error("sync.next_event_seq"))?;

        u64::try_from(seq)
            .map(EventSeq)
            .map_err(|_| SyncError::Storage(StorageError))
    }

    async fn insert_event(
        &self,
        tx: &mut PgTx,
        user: UserId,
        seq: EventSeq,
        event: &NewUserEvent,
    ) -> Result<(), SyncError> {
        let event_seq = i64::try_from(seq.0).map_err(|_| SyncError::Storage(StorageError))?;
        let sequence_number = event
            .sequence_number
            .map(|s| i64::try_from(s.0))
            .transpose()
            .map_err(|_| SyncError::Storage(StorageError))?;

        sqlx::query!(
            r#"
            INSERT INTO user_events (
                user_id,
                event_seq,
                event_type,
                conversation_id,
                message_id,
                sequence_number,
                actor_id
            )
            VALUES ($1, $2, $3, $4, $5, $6, $7)
            "#,
            user.0,
            event_seq,
            event.event_type.as_str(),
            event.conversation_id.map(|id| id.0),
            event.message_id.map(|id| id.0),
            sequence_number,
            event.actor_id.map(|id| id.0),
        )
        .execute(&mut **tx)
        .await
        .map_err(storage_error("sync.insert_event"))?;

        Ok(())
    }

    async fn page_events(
        &self,
        tx: &mut PgTx,
        user: UserId,
        after: EventSeq,
        limit: usize,
    ) -> Result<Vec<UserEvent>, SyncError> {
        let after_seq = i64::try_from(after.0).map_err(|_| SyncError::Storage(StorageError))?;
        let limit = i64::try_from(limit).map_err(|_| SyncError::Storage(StorageError))?;

        let rows = sqlx::query!(
            r#"
            SELECT user_id, event_seq, event_type, conversation_id, message_id, sequence_number, actor_id, created_at
            FROM user_events
            WHERE user_id = $1 AND event_seq > $2
            ORDER BY event_seq ASC
            LIMIT $3
            "#,
            user.0,
            after_seq,
            limit,
        )
        .fetch_all(&mut **tx)
        .await
        .map_err(storage_error("sync.page_events"))?;

        rows.into_iter()
            .map(|row| {
                let event_seq = u64::try_from(row.event_seq)
                    .map(EventSeq)
                    .map_err(|_| SyncError::Storage(StorageError))?;
                let unrepresentable = |reason| SyncError::Unrepresentable { event_seq, reason };
                let event_type = row
                    .event_type
                    .parse::<EventType>()
                    .map_err(unrepresentable)?;
                let conversation_id = row
                    .conversation_id
                    .map(ConversationId)
                    .ok_or_else(|| unrepresentable(UnrepresentableReason::MissingConversation))?;
                let sequence_number = row
                    .sequence_number
                    .map(|n| u64::try_from(n).map(SequenceNumber))
                    .transpose()
                    .map_err(|_| SyncError::Storage(StorageError))?;
                Ok(UserEvent {
                    user_id: UserId(row.user_id),
                    event_seq,
                    event_type,
                    conversation_id,
                    message_id: row.message_id.map(MessageId),
                    sequence_number,
                    actor_id: row.actor_id.map(UserId),
                    created_at: row.created_at,
                })
            })
            .collect()
    }

    async fn head(&self, tx: &mut PgTx, user: UserId) -> Result<EventSeq, SyncError> {
        let row = sqlx::query_scalar!(
            r#"
            SELECT last_event_seq
            FROM user_event_counters
            WHERE user_id = $1
            "#,
            user.0,
        )
        .fetch_optional(&mut **tx)
        .await
        .map_err(storage_error("sync.head"))?;

        match row {
            Some(seq) => u64::try_from(seq)
                .map(EventSeq)
                .map_err(|_| SyncError::Storage(StorageError)),
            None => Ok(EventSeq(0)),
        }
    }
}

impl SyncReceiptRepository<PgTx> for PgSyncRepository {
    async fn cursor_bounds(&self, tx: &mut PgTx, user: UserId) -> Result<CursorBounds, SyncError> {
        let row = sqlx::query!(
            r#"
            SELECT last_event_seq, pruned_before_seq
            FROM user_event_counters
            WHERE user_id = $1
            "#,
            user.0,
        )
        .fetch_optional(&mut **tx)
        .await
        .map_err(storage_error("sync.cursor_bounds"))?;

        match row {
            Some(row) => Ok(CursorBounds {
                head: u64::try_from(row.last_event_seq)
                    .map(EventSeq)
                    .map_err(|_| SyncError::Storage(StorageError))?,
                pruned_before_seq: u64::try_from(row.pruned_before_seq)
                    .map(EventSeq)
                    .map_err(|_| SyncError::Storage(StorageError))?,
            }),
            None => Ok(CursorBounds {
                head: EventSeq(0),
                pruned_before_seq: EventSeq(0),
            }),
        }
    }

    async fn reserve_event_seqs(
        &self,
        tx: &mut PgTx,
        user: UserId,
        count: u64,
    ) -> Result<Option<EventSeq>, SyncError> {
        if count == 0 {
            return Err(SyncError::Storage(StorageError));
        }
        let delta = i64::try_from(count).map_err(|_| SyncError::Storage(StorageError))?;
        use sqlx::Acquire;
        let mut savepoint = tx
            .begin()
            .await
            .map_err(storage_error("sync.receipt_savepoint"))?;
        let seq = sqlx::query_scalar!(
            r#"
            INSERT INTO user_event_counters (user_id, last_event_seq)
            VALUES ($1, $2)
            ON CONFLICT (user_id) DO UPDATE
            SET last_event_seq = user_event_counters.last_event_seq + $2
            RETURNING last_event_seq
            "#,
            user.0,
            delta,
        )
        .fetch_one(&mut *savepoint)
        .await
        .map_err(storage_error("sync.reserve_event_seqs"))?;

        let live =
            sqlx::query_scalar!("SELECT deleted_at IS NULL FROM users WHERE id = $1", user.0)
                .fetch_one(&mut *savepoint)
                .await
                .map_err(storage_error("sync.receipt_recipient"))?;
        if !live.unwrap_or(false) {
            savepoint
                .rollback()
                .await
                .map_err(storage_error("sync.receipt_rollback"))?;
            return Ok(None);
        }
        savepoint
            .commit()
            .await
            .map_err(storage_error("sync.receipt_release"))?;

        u64::try_from(seq)
            .map(|seq| Some(EventSeq(seq)))
            .map_err(|_| SyncError::Storage(StorageError))
    }
}

impl DeletionCounterRepository<PgTx> for PgSyncRepository {
    async fn lock_deletion_counter(&self, tx: &mut PgTx, user: UserId) -> Result<(), SyncError> {
        sqlx::query!("INSERT INTO user_event_counters (user_id, last_event_seq) VALUES ($1, 0) ON CONFLICT (user_id) DO UPDATE SET last_event_seq = user_event_counters.last_event_seq", user.0)
            .execute(&mut **tx).await.map_err(storage_error("sync.lock_deletion_counter"))?;
        Ok(())
    }
}

impl RemovalEvents<PgTx> for PgSyncRepository {
    async fn lock_counter(&self, tx: &mut PgTx, user: UserId) -> Result<(), StorageError> {
        sqlx::query!(
            "SELECT user_id FROM user_event_counters WHERE user_id = $1 FOR UPDATE",
            user.0
        )
        .fetch_optional(&mut **tx)
        .await
        .map_err(storage_error("sync.removal_lock"))?;
        Ok(())
    }
    async fn remove_batch(
        &self,
        tx: &mut PgTx,
        user: UserId,
        limit: i64,
    ) -> Result<bool, StorageError> {
        sqlx::query!("DELETE FROM user_events WHERE user_id = $1 AND event_seq IN (SELECT event_seq FROM user_events WHERE user_id = $1 ORDER BY event_seq LIMIT $2)", user.0, limit)
            .execute(&mut **tx).await.map_err(storage_error("sync.removal_events"))?;
        let row = sqlx::query!(
            r#"SELECT EXISTS (SELECT 1 FROM user_events WHERE user_id = $1) AS "exists!""#,
            user.0
        )
        .fetch_one(&mut **tx)
        .await
        .map_err(storage_error("sync.removal_remaining"))?;
        Ok(row.exists)
    }
    async fn remove_counter(&self, tx: &mut PgTx, user: UserId) -> Result<(), StorageError> {
        sqlx::query!("DELETE FROM user_event_counters WHERE user_id = $1", user.0)
            .execute(&mut **tx)
            .await
            .map_err(storage_error("sync.removal_counter"))?;
        Ok(())
    }
}

impl RemainingEvents<PgTx> for PgSyncRepository {
    async fn remaining(&self, tx: &mut PgTx, user: UserId) -> Result<(bool, bool), StorageError> {
        let row = sqlx::query!(r#"SELECT EXISTS (SELECT 1 FROM user_events WHERE user_id = $1) AS "events!", EXISTS (SELECT 1 FROM user_event_counters WHERE user_id = $1) AS "counter!""#, user.0).fetch_one(&mut **tx).await.map_err(storage_error("removal.remaining"))?;
        Ok((row.events, row.counter))
    }
}
