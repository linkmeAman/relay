//! PostgreSQL single-snapshot delivery discovery and recomputation queries (ADR-053, BE-023, BE-035).

use relay_domain::{ConversationId, EventSeq, MessageId, SequenceNumber, UserId};

use crate::{
    infrastructure::postgres::{PgTx, failure::storage_error},
    modules::{
        conversations::AdvancingMember,
        receipts::{
            DeliveryCandidateSnapshot, DeliveryReceiptTarget, DeliveryRecomputeSnapshot,
            DeliverySnapshotRepository, PeerMessageRef,
        },
        uow::StorageError,
    },
};

/// PostgreSQL-backed read-only snapshot repository for delivery receipt discovery and recomputation.
#[derive(Clone, Copy, Default)]
pub struct PgDeliverySnapshotRepository;

impl DeliverySnapshotRepository<PgTx> for PgDeliverySnapshotRepository {
    async fn discover_candidates(
        &self,
        tx: &mut PgTx,
        user_id: UserId,
        prev_max: EventSeq,
        cursor: EventSeq,
    ) -> Result<DeliveryCandidateSnapshot, StorageError> {
        let prev_max_i64 = i64::try_from(prev_max.0).map_err(|_| StorageError)?;
        let cursor_i64 = i64::try_from(cursor.0).map_err(|_| StorageError)?;

        let rows = sqlx::query!(
            r#"
            WITH ctr AS (
                SELECT
                    COALESCE((SELECT last_event_seq FROM user_event_counters WHERE user_id = $1), 0) AS head,
                    COALESCE((SELECT pruned_before_seq FROM user_event_counters WHERE user_id = $1), 0) AS pruned_before_seq
            ),
            touched AS MATERIALIZED (
                SELECT ue.conversation_id
                FROM ctr
                JOIN user_events ue
                  ON $2 >= ctr.pruned_before_seq
                 AND ue.user_id = $1
                 AND ue.event_seq > $2
                 AND ue.event_seq <= $3
                 AND ue.event_type = 'message.new'
                 AND ue.conversation_id IS NOT NULL
                GROUP BY ue.conversation_id
            ),
            cands AS (
                SELECT cm.conversation_id
                FROM touched t
                JOIN conversation_members cm
                  ON cm.user_id = $1
                 AND cm.conversation_id = t.conversation_id
                JOIN conversation_counters cc
                  ON cc.conversation_id = cm.conversation_id
                WHERE cm.last_delivered_sequence < cc.last_sequence
                UNION ALL
                SELECT cm.conversation_id
                FROM ctr
                JOIN conversation_members cm
                  ON cm.user_id = $1
                JOIN conversation_counters cc
                  ON cc.conversation_id = cm.conversation_id
                WHERE $2 < ctr.pruned_before_seq
                  AND cm.last_delivered_sequence < cc.last_sequence
            )
            SELECT
                ctr.head AS "head!",
                ctr.pruned_before_seq AS "pruned_before_seq!",
                cands.conversation_id AS "conversation_id?"
            FROM ctr
            LEFT JOIN cands ON true
            ORDER BY cands.conversation_id ASC
            "#,
            user_id.0,
            prev_max_i64,
            cursor_i64,
        )
        .fetch_all(&mut **tx)
        .await
        .map_err(storage_error("receipts.discover_candidates"))?;

        let first = rows.first().ok_or(StorageError)?;
        let head = u64::try_from(first.head)
            .map(EventSeq)
            .map_err(|_| StorageError)?;
        let pruned_before_seq = u64::try_from(first.pruned_before_seq)
            .map(EventSeq)
            .map_err(|_| StorageError)?;
        let conversation_ids = rows
            .into_iter()
            .filter_map(|row| row.conversation_id.map(ConversationId))
            .collect();

        Ok(DeliveryCandidateSnapshot {
            head,
            pruned_before_seq,
            conversation_ids,
        })
    }

    async fn recompute_and_check_pruning(
        &self,
        tx: &mut PgTx,
        user_id: UserId,
        cursor: EventSeq,
        locked: &[AdvancingMember],
    ) -> Result<DeliveryRecomputeSnapshot, StorageError> {
        let cursor_i64 = i64::try_from(cursor.0).map_err(|_| StorageError)?;
        let conv_ids: Vec<sqlx::types::Uuid> = locked.iter().map(|m| m.conversation_id.0).collect();
        let old_delivered: Vec<i64> = locked
            .iter()
            .map(|m| i64::try_from(m.last_delivered_sequence.0).map_err(|_| StorageError))
            .collect::<Result<_, _>>()?;

        let rows = sqlx::query!(
            r#"
            WITH ctr AS (
                SELECT
                    COALESCE((SELECT last_event_seq FROM user_event_counters WHERE user_id = $1), 0) AS head,
                    COALESCE((SELECT pruned_before_seq FROM user_event_counters WHERE user_id = $1), 0) AS pruned_before_seq
            ),
            locked AS (
                SELECT conv_id, old_delivered
                FROM UNNEST($3::uuid[], $4::bigint[]) AS t(conv_id, old_delivered)
            ),
            next_above AS MATERIALIZED (
                SELECT ue.conversation_id, MIN(ue.sequence_number) AS min_seq
                FROM user_events ue
                WHERE ue.user_id = $1
                  AND ue.event_seq > $2
                  AND ue.event_type = 'message.new'
                  AND ue.conversation_id IS NOT NULL
                  AND ue.sequence_number IS NOT NULL
                GROUP BY ue.conversation_id
            ),
            recomputed AS (
                SELECT
                    l.conv_id,
                    l.old_delivered,
                    COALESCE(na.min_seq - 1, cc.last_sequence) AS covered_seq
                FROM locked l
                JOIN conversation_counters cc ON cc.conversation_id = l.conv_id
                LEFT JOIN next_above na ON na.conversation_id = l.conv_id
            ),
            peer_msgs AS (
                SELECT
                    r.conv_id,
                    r.covered_seq,
                    m.id AS msg_id,
                    m.sender_id AS msg_sender_id,
                    m.sequence_number AS msg_seq
                FROM recomputed r
                LEFT JOIN LATERAL (
                    SELECT id, sender_id, sequence_number
                    FROM messages
                    WHERE conversation_id = r.conv_id
                      AND sequence_number > r.old_delivered
                      AND sequence_number <= r.covered_seq
                      AND sender_id <> $1
                      AND NOT EXISTS (
                          SELECT 1 FROM contact_stops s
                          WHERE s.from_user = $1 AND s.to_user = messages.sender_id
                      )
                    ORDER BY sequence_number DESC
                    LIMIT 1
                ) m ON true
                WHERE r.covered_seq > r.old_delivered
            )
            SELECT
                ctr.head AS "head!",
                ctr.pruned_before_seq AS "pruned_before_seq!",
                pm.conv_id AS "conversation_id?",
                pm.covered_seq AS "covered_seq?",
                pm.msg_id AS "message_id?",
                pm.msg_sender_id AS "sender_id?",
                pm.msg_seq AS "message_sequence?"
            FROM ctr
            LEFT JOIN peer_msgs pm ON true
            ORDER BY pm.conv_id ASC
            "#,
            user_id.0,
            cursor_i64,
            &conv_ids,
            &old_delivered,
        )
        .fetch_all(&mut **tx)
        .await
        .map_err(storage_error("receipts.recompute_and_check_pruning"))?;

        let first = rows.first().ok_or(StorageError)?;
        let head = u64::try_from(first.head)
            .map(EventSeq)
            .map_err(|_| StorageError)?;
        let pruned_before_seq = u64::try_from(first.pruned_before_seq)
            .map(EventSeq)
            .map_err(|_| StorageError)?;

        let mut targets = Vec::new();
        for row in rows {
            let (Some(conv_id), Some(covered_seq)) = (row.conversation_id, row.covered_seq) else {
                continue;
            };
            let covered_seq = u64::try_from(covered_seq)
                .map(SequenceNumber)
                .map_err(|_| StorageError)?;
            let peer_message = match (row.message_id, row.sender_id, row.message_sequence) {
                (Some(msg_id), Some(sender_id), Some(msg_seq)) => Some(PeerMessageRef {
                    message_id: MessageId(msg_id),
                    sender_id: UserId(sender_id),
                    sequence_number: SequenceNumber(
                        u64::try_from(msg_seq).map_err(|_| StorageError)?,
                    ),
                }),
                _ => None,
            };
            targets.push(DeliveryReceiptTarget {
                conversation_id: ConversationId(conv_id),
                covered_seq,
                peer_message,
            });
        }

        Ok(DeliveryRecomputeSnapshot {
            head,
            pruned_before_seq,
            targets,
        })
    }
}
