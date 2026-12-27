//! PostgreSQL contact-stop repository (ADR-063, ARC-022).
use crate::{
    infrastructure::postgres::{
        PgTx, conversations::PgConversationRepository, failure::storage_error,
    },
    modules::{
        conversations::{
            BlockedPeopleReader, BlockedPerson, BlockedPersonCursor, ContactStop,
            ContactStopReason, ContactStopRemoval, ContactStopRepository, ReceiptPositions,
        },
        uow::{EligibilityBarrier, StorageError},
    },
};
use relay_domain::{ConversationId, SequenceNumber, UserId};

// Stable across server versions; its high 16 bits differ from the pair-lock namespace.
const ELIGIBILITY_KEY: i64 = 0x524d_0000_0000_0000;

/// Waits for the exclusive advisory lock `key`, held until the transaction ends.
async fn lock_exclusive(
    tx: &mut PgTx,
    key: i64,
    operation: &'static str,
) -> Result<(), StorageError> {
    sqlx::query_scalar!("SELECT pg_advisory_xact_lock($1::bigint)", key)
        .fetch_one(&mut **tx)
        .await
        .map_err(storage_error(operation))?;
    Ok(())
}

impl EligibilityBarrier<PgTx> for PgConversationRepository {
    async fn lock_shared(&self, tx: &mut PgTx) -> Result<(), StorageError> {
        sqlx::query_scalar!(
            "SELECT pg_advisory_xact_lock_shared($1::bigint)",
            ELIGIBILITY_KEY
        )
        .fetch_one(&mut **tx)
        .await
        .map_err(storage_error("eligibility.lock_shared"))?;
        Ok(())
    }

    async fn lock_exclusive(&self, tx: &mut PgTx) -> Result<(), StorageError> {
        lock_exclusive(tx, ELIGIBILITY_KEY, "eligibility.lock_exclusive").await
    }
}

/// Sorted-ID advisory key tagged in the high 16 bits with a Relay namespace (`ADR-063`).
/// The key must remain identical across all server versions running together.
fn pair_lock_key(a: UserId, b: UserId) -> i64 {
    use sha2::{Digest, Sha256};
    let mut ids = [a.0, b.0];
    ids.sort();
    let mut hasher = Sha256::new();
    hasher.update(ids[0].as_bytes());
    hasher.update(ids[1].as_bytes());
    let bits = hasher.finalize()[..8]
        .iter()
        .fold(0u64, |bits, byte| (bits << 8) | u64::from(*byte));
    (0x524C_0000_0000_0000 | (bits & 0x0000_FFFF_FFFF_FFFF)) as i64
}

fn decode_seq(v: Option<i64>) -> Result<Option<SequenceNumber>, StorageError> {
    v.map(|v| {
        u64::try_from(v)
            .map(SequenceNumber)
            .map_err(|_| StorageError)
    })
    .transpose()
}

fn encode_seq(v: Option<SequenceNumber>) -> Result<Option<i64>, StorageError> {
    v.map(|s| i64::try_from(s.0).map_err(|_| StorageError))
        .transpose()
}

impl ContactStopRepository<PgTx> for PgConversationRepository {
    async fn lock_pair(&self, tx: &mut PgTx, a: UserId, b: UserId) -> Result<(), StorageError> {
        lock_exclusive(tx, pair_lock_key(a, b), "conversations.lock_pair").await
    }

    async fn lock_chat_counter(
        &self,
        tx: &mut PgTx,
        conversation_id: ConversationId,
    ) -> Result<(), StorageError> {
        sqlx::query_scalar!(
            "SELECT conversation_id FROM conversation_counters
             WHERE conversation_id = $1 FOR NO KEY UPDATE",
            conversation_id.0,
        )
        .fetch_one(&mut **tx)
        .await
        .map_err(storage_error("conversations.lock_chat_counter"))?;
        Ok(())
    }

    async fn lock_receipt_positions(
        &self,
        tx: &mut PgTx,
        conversation_id: ConversationId,
        creator: UserId,
    ) -> Result<ReceiptPositions, StorageError> {
        let row = sqlx::query!(
            "SELECT last_delivered_sequence, last_read_sequence FROM conversation_members
             WHERE conversation_id = $1 AND user_id = $2 FOR UPDATE",
            conversation_id.0,
            creator.0,
        )
        .fetch_one(&mut **tx)
        .await
        .map_err(storage_error("conversations.lock_receipt_positions"))?;
        let position = |seq: i64| {
            u64::try_from(seq)
                .map(SequenceNumber)
                .map_err(|_| StorageError)
        };
        Ok(ReceiptPositions {
            delivered: position(row.last_delivered_sequence)?,
            read: position(row.last_read_sequence)?,
        })
    }

    async fn stops_between(
        &self,
        tx: &mut PgTx,
        a: UserId,
        b: UserId,
    ) -> Result<Vec<ContactStop>, StorageError> {
        let rows = sqlx::query!(
            "SELECT from_user, to_user, reason, frozen_delivered_sequence, frozen_read_sequence
             FROM contact_stops
             WHERE (from_user = $1 AND to_user = $2) OR (from_user = $2 AND to_user = $1)
             ORDER BY from_user, to_user, reason",
            a.0,
            b.0,
        )
        .fetch_all(&mut **tx)
        .await
        .map_err(storage_error("conversations.stops_between"))?;
        rows.into_iter()
            .map(|row| {
                let reason = match row.reason.as_str() {
                    "block" => ContactStopReason::Block,
                    "ended" => ContactStopReason::Ended,
                    _ => return Err(StorageError),
                };
                Ok(ContactStop {
                    from_user: UserId(row.from_user),
                    to_user: UserId(row.to_user),
                    reason,
                    frozen_delivered_sequence: decode_seq(row.frozen_delivered_sequence)?,
                    frozen_read_sequence: decode_seq(row.frozen_read_sequence)?,
                })
            })
            .collect()
    }

    async fn insert_stop(&self, tx: &mut PgTx, stop: ContactStop) -> Result<bool, StorageError> {
        let delivered = encode_seq(stop.frozen_delivered_sequence)?;
        let read = encode_seq(stop.frozen_read_sequence)?;
        let res = sqlx::query!(
            "INSERT INTO contact_stops
                (from_user, to_user, reason, frozen_delivered_sequence, frozen_read_sequence)
             SELECT $1, $2, $3,
                    CASE WHEN prior.from_user IS NOT NULL THEN prior.frozen_delivered_sequence
                         ELSE $4::bigint END,
                    CASE WHEN prior.from_user IS NOT NULL THEN prior.frozen_read_sequence
                         ELSE $5::bigint END
             FROM (SELECT 1) AS one
             LEFT JOIN LATERAL (
                 SELECT from_user, frozen_delivered_sequence, frozen_read_sequence
                 FROM contact_stops
                 WHERE from_user = $1 AND to_user = $2
                 ORDER BY created_at, reason LIMIT 1
             ) AS prior ON true
             ON CONFLICT (from_user, to_user, reason) DO NOTHING",
            stop.from_user.0,
            stop.to_user.0,
            stop.reason.as_str(),
            delivered,
            read,
        )
        .execute(&mut **tx)
        .await
        .map_err(storage_error("conversations.insert_stop"))?;
        Ok(res.rows_affected() == 1)
    }

    async fn remove_stop(
        &self,
        tx: &mut PgTx,
        from_user: UserId,
        to_user: UserId,
        reason: ContactStopReason,
    ) -> Result<bool, StorageError> {
        let res = sqlx::query!(
            "DELETE FROM contact_stops WHERE from_user = $1 AND to_user = $2 AND reason = $3",
            from_user.0,
            to_user.0,
            reason.as_str(),
        )
        .execute(&mut **tx)
        .await
        .map_err(storage_error("conversations.remove_stop"))?;
        Ok(res.rows_affected() == 1)
    }
}

impl BlockedPeopleReader<PgTx> for PgConversationRepository {
    async fn blocked_people_page(
        &self,
        tx: &mut PgTx,
        from_user: UserId,
        limit: usize,
        cursor: Option<BlockedPersonCursor>,
    ) -> Result<Vec<BlockedPerson>, StorageError> {
        if !(1..=101).contains(&limit) {
            return Err(StorageError);
        }
        let created_at = cursor.map(|key| key.created_at);
        let cursor_user = cursor.map(|key| key.user_id.0);
        let limit = i64::try_from(limit).map_err(|_| StorageError)?;
        let rows = sqlx::query!(
            r#"
            SELECT s.to_user, CASE WHEN visibility.name_hidden THEN '' ELSE u.handle END AS "handle!",
                   s.created_at, visibility.name_hidden AS "name_hidden!"
            FROM contact_stops s
            JOIN users u ON u.id = s.to_user
            CROSS JOIN LATERAL (
                SELECT NOT EXISTS (
                    SELECT 1 FROM conversations c
                    WHERE c.kind = 'direct' AND c.direct_key =
                        LEAST(s.from_user, s.to_user)::text || ':' ||
                        GREATEST(s.from_user, s.to_user)::text
                ) AS name_hidden
            ) visibility
            WHERE s.from_user = $1
              AND s.reason = 'block'
              AND u.deleted_at IS NULL
              AND (
                  $3::timestamptz IS NULL
                  OR s.created_at < $3
                  OR (s.created_at = $3 AND s.to_user >= $4::uuid)
              )
            ORDER BY s.created_at DESC, s.to_user ASC
            LIMIT $2
            "#,
            from_user.0,
            limit,
            created_at,
            cursor_user,
        )
        .fetch_all(&mut **tx)
        .await
        .map_err(storage_error("conversations.blocked_people_page"))?;
        Ok(rows
            .into_iter()
            .map(|row| BlockedPerson {
                user_id: UserId(row.to_user),
                handle: row.handle,
                name_hidden: row.name_hidden,
                created_at: row.created_at,
            })
            .collect())
    }
}

impl ContactStopRemoval<PgTx> for PgConversationRepository {
    async fn remove_stops_of(&self, tx: &mut PgTx, user: UserId) -> Result<u64, StorageError> {
        // Lock in primary key order before deleting so concurrent deletions of two users
        // sharing stops acquire row locks in the same order without cycling.
        let res = sqlx::query!(
            "WITH target AS MATERIALIZED (
                SELECT from_user, to_user, reason
                FROM contact_stops
                WHERE from_user = $1 OR to_user = $1
                ORDER BY from_user, to_user, reason
                FOR UPDATE
            )
            DELETE FROM contact_stops cs
            USING target t
            WHERE cs.from_user = t.from_user
              AND cs.to_user = t.to_user
              AND cs.reason = t.reason",
            user.0,
        )
        .execute(&mut **tx)
        .await
        .map_err(storage_error("conversations.remove_stops_of"))?;
        Ok(res.rows_affected())
    }

    async fn stops_left(&self, tx: &mut PgTx, user: UserId) -> Result<i64, StorageError> {
        sqlx::query_scalar!(
            "SELECT count(*) AS \"count!\"
             FROM contact_stops
             WHERE from_user = $1 OR to_user = $1",
            user.0,
        )
        .fetch_one(&mut **tx)
        .await
        .map_err(storage_error("conversations.stops_left"))
    }
}

#[cfg(test)]
mod pair_lock_tests {
    use super::*;
    use uuid::Uuid;

    #[test]
    fn key_is_stable_symmetric_and_namespaced() {
        let a = UserId(Uuid::from_u128(1));
        let b1 = UserId(Uuid::from_u128(0x01000000_0000_0000_0000_000000ee447b));
        let b2 = UserId(Uuid::from_u128(0x01000000_0000_0000_0000_000001bf75e6));
        let key = pair_lock_key(a, b1);
        // Never update this value: concurrent server versions must use the same key.
        assert_eq!(key, 0x524c_946b_77c2_154f);
        assert_eq!(key, pair_lock_key(b1, a));
        assert_eq!(key, pair_lock_key(a, b2));
        assert_eq!((key as u64) >> 48, 0x524c);
        // Every pair key has this prefix, regardless of its remaining 48 bits.
        assert!(
            !(0x524c_0000_0000_0000..=0x524c_ffff_ffff_ffff).contains(&(ELIGIBILITY_KEY as u64))
        );
    }
}
