//! Taste-owned PostgreSQL removal and retention cleanup (`ADR-062`, `ADR-064`, `ARC-022`).

use crate::{
    infrastructure::postgres::{PgTx, failure::storage_error, taste::PgTasteRepository},
    modules::{
        taste::{ExpiredIntroduction, LeftPeriod, LeftPeriodCursor, TasteRemovalRepository},
        uow::StorageError,
    },
};
use relay_domain::UserId;
use sqlx::types::Uuid;
use time::OffsetDateTime;

impl TasteRemovalRepository<PgTx> for PgTasteRepository {
    async fn remove_all(&self, tx: &mut PgTx, user: UserId) -> Result<(), StorageError> {
        // Lock shared rows in primary key order before deleting so concurrent deletions of two
        // users sharing matches or introductions cannot deadlock without taking pair locks or the
        // other user's row.
        sqlx::query!(
            "WITH target AS MATERIALIZED (
                SELECT user_a, user_b
                FROM taste_matches
                WHERE user_a = $1 OR user_b = $1
                ORDER BY user_a, user_b
                FOR UPDATE
            )
            DELETE FROM taste_matches m
            USING target t
            WHERE m.user_a = t.user_a AND m.user_b = t.user_b",
            user.0,
        )
        .execute(&mut **tx)
        .await
        .map_err(storage_error("taste.remove_all_matches"))?;

        // Deleting taste_introductions cascades to sides, scores and likes for both users.
        sqlx::query!(
            "WITH target AS MATERIALIZED (
                SELECT id
                FROM taste_introductions
                WHERE user_a = $1 OR user_b = $1
                ORDER BY id
                FOR UPDATE
            )
            DELETE FROM taste_introductions i
            USING target t
            WHERE i.id = t.id",
            user.0,
        )
        .execute(&mut **tx)
        .await
        .map_err(storage_error("taste.remove_all_introductions"))?;

        // Lock owned and shared snapshot rows together in primary key order for concurrent deletions.
        sqlx::query!(
            "WITH target AS MATERIALIZED (
                SELECT round_number, membership_id FROM taste_round_snapshot
                WHERE membership_id IN (SELECT id FROM taste_memberships WHERE user_id = $1)
                   OR (snapshot #> '{2,disallowed}') ? $1::uuid::text
                ORDER BY round_number, membership_id FOR UPDATE
            )
            UPDATE taste_round_snapshot s
            SET snapshot = CASE WHEN (s.snapshot #> '{2,disallowed}') ? $1::uuid::text
                THEN jsonb_set(s.snapshot, '{2,disallowed}', (s.snapshot #> '{2,disallowed}') - $1::uuid::text)
                ELSE s.snapshot END
            FROM target t WHERE s.round_number = t.round_number AND s.membership_id = t.membership_id",
            user.0,
        )
        .execute(&mut **tx)
        .await
        .map_err(storage_error("taste.remove_all_snapshot_references"))?;

        sqlx::query!(
            "DELETE FROM taste_round_snapshot
             WHERE membership_id IN (SELECT id FROM taste_memberships WHERE user_id = $1)",
            user.0,
        )
        .execute(&mut **tx)
        .await
        .map_err(storage_error("taste.remove_all_snapshots"))?;

        sqlx::query!(
            "DELETE FROM taste_waits
             WHERE membership_id IN (SELECT id FROM taste_memberships WHERE user_id = $1)",
            user.0,
        )
        .execute(&mut **tx)
        .await
        .map_err(storage_error("taste.remove_all_waits"))?;

        sqlx::query!(
            "DELETE FROM taste_answer_revisions
             WHERE membership_id IN (SELECT id FROM taste_memberships WHERE user_id = $1)",
            user.0,
        )
        .execute(&mut **tx)
        .await
        .map_err(storage_error("taste.remove_all_revisions"))?;

        sqlx::query!(
            "DELETE FROM taste_answers
             WHERE membership_id IN (SELECT id FROM taste_memberships WHERE user_id = $1)",
            user.0,
        )
        .execute(&mut **tx)
        .await
        .map_err(storage_error("taste.remove_all_answers"))?;

        sqlx::query!("DELETE FROM taste_memberships WHERE user_id = $1", user.0)
            .execute(&mut **tx)
            .await
            .map_err(storage_error("taste.remove_all_memberships"))?;

        sqlx::query!("DELETE FROM taste_adult_answers WHERE user_id = $1", user.0)
            .execute(&mut **tx)
            .await
            .map_err(storage_error("taste.remove_all_adult_answer"))?;

        Ok(())
    }

    async fn left_over(&self, tx: &mut PgTx, user: UserId) -> Result<i64, StorageError> {
        sqlx::query_scalar!(
            "SELECT (
                (SELECT count(*) FROM taste_adult_answers WHERE user_id = $1)
                + (SELECT count(*) FROM taste_memberships WHERE user_id = $1)
                + (SELECT count(*) FROM taste_answers
                   WHERE membership_id IN (SELECT id FROM taste_memberships WHERE user_id = $1))
                + (SELECT count(*) FROM taste_answer_revisions
                   WHERE membership_id IN (SELECT id FROM taste_memberships WHERE user_id = $1)
                      OR device_id IN (SELECT id FROM devices WHERE user_id = $1))
                + (SELECT count(*) FROM taste_round_snapshot
                   WHERE membership_id IN (SELECT id FROM taste_memberships WHERE user_id = $1))
                + (SELECT count(*) FROM taste_round_snapshot
                   WHERE (snapshot #> '{2,disallowed}') ? $1::uuid::text
                     AND membership_id NOT IN (SELECT id FROM taste_memberships WHERE user_id = $1))
                + (SELECT count(*) FROM taste_waits
                   WHERE membership_id IN (SELECT id FROM taste_memberships WHERE user_id = $1))
                + (SELECT count(*) FROM taste_introductions WHERE user_a = $1 OR user_b = $1)
                + (SELECT count(*) FROM taste_introduction_sides
                   WHERE user_id = $1
                      OR other_user_id = $1
                      OR membership_id IN (SELECT id FROM taste_memberships WHERE user_id = $1))
                + (SELECT count(*) FROM taste_introduction_scores
                   WHERE introduction_id IN (SELECT id FROM taste_introductions WHERE user_a = $1 OR user_b = $1)
                      OR membership_a IN (SELECT id FROM taste_memberships WHERE user_id = $1)
                      OR membership_b IN (SELECT id FROM taste_memberships WHERE user_id = $1))
                + (SELECT count(*) FROM taste_introduction_likes
                   WHERE introduction_id IN (SELECT id FROM taste_introductions WHERE user_a = $1 OR user_b = $1))
                + (SELECT count(*) FROM taste_matches WHERE user_a = $1 OR user_b = $1)
            ) AS \"count!\"",
            user.0,
        )
        .fetch_one(&mut **tx)
        .await
        .map_err(storage_error("taste.left_over"))
    }

    async fn left_periods(
        &self,
        tx: &mut PgTx,
        now: OffsetDateTime,
        after: Option<LeftPeriodCursor>,
        limit: usize,
    ) -> Result<Vec<LeftPeriod>, StorageError> {
        let after_left_at = after.map(|c| c.left_at);
        let after_id = after.map(|c| c.id);
        let limit = i64::try_from(limit).map_err(|_| StorageError)?;
        let rows = sqlx::query!(
            "SELECT m.id, m.user_id, m.left_at AS \"left_at!\"
             FROM taste_memberships m
             WHERE m.left_at IS NOT NULL
               AND (
                   $2::timestamptz IS NULL
                   OR m.left_at > $2
                   OR (m.left_at = $2 AND m.id > $3::uuid)
               )
               AND NOT (
                   m.nickname = ''
                   AND EXISTS (
                       SELECT 1 FROM taste_introductions i
                       WHERE (i.membership_a = m.id OR i.membership_b = m.id)
                         AND i.closes_at > $1
                   )
                   AND NOT EXISTS (
                       SELECT 1 FROM taste_introductions i
                       WHERE (i.membership_a = m.id OR i.membership_b = m.id)
                         AND i.closes_at <= $1
                   )
               )
             ORDER BY m.left_at ASC, m.id ASC
             LIMIT $4",
            now,
            after_left_at,
            after_id,
            limit,
        )
        .fetch_all(&mut **tx)
        .await
        .map_err(storage_error("taste.left_periods"))?;

        Ok(rows
            .into_iter()
            .map(|r| LeftPeriod {
                id: r.id,
                user_id: UserId(r.user_id),
                left_at: r.left_at,
            })
            .collect())
    }

    async fn clean_left_period(
        &self,
        tx: &mut PgTx,
        period: Uuid,
        user: UserId,
        now: OffsetDateTime,
    ) -> Result<bool, StorageError> {
        let exists = sqlx::query_scalar!(
            "SELECT id
             FROM taste_memberships
             WHERE id = $1 AND user_id = $2 AND left_at IS NOT NULL
             FOR UPDATE",
            period,
            user.0,
        )
        .fetch_optional(&mut **tx)
        .await
        .map_err(storage_error("taste.clean_lock_period"))?;
        if exists.is_none() {
            return Ok(false);
        }

        sqlx::query!("DELETE FROM taste_answers WHERE membership_id = $1", period,)
            .execute(&mut **tx)
            .await
            .map_err(storage_error("taste.clean_answers"))?;

        sqlx::query!(
            "DELETE FROM taste_answer_revisions WHERE membership_id = $1",
            period,
        )
        .execute(&mut **tx)
        .await
        .map_err(storage_error("taste.clean_revisions"))?;

        sqlx::query!(
            "DELETE FROM taste_round_snapshot WHERE membership_id = $1",
            period,
        )
        .execute(&mut **tx)
        .await
        .map_err(storage_error("taste.clean_snapshots"))?;

        sqlx::query!("DELETE FROM taste_waits WHERE membership_id = $1", period)
            .execute(&mut **tx)
            .await
            .map_err(storage_error("taste.clean_waits"))?;

        sqlx::query!(
            "UPDATE taste_memberships
             SET nickname = '',
                 city = '',
                 language = '',
                 intent = '',
                 humour_tags = '{}'
             WHERE id = $1",
            period,
        )
        .execute(&mut **tx)
        .await
        .map_err(storage_error("taste.clean_scrub_profile"))?;

        let intros = sqlx::query!(
            "SELECT id, closes_at <= $2 AS \"expired!\"
             FROM taste_introductions
             WHERE membership_a = $1 OR membership_b = $1
             ORDER BY id
             FOR UPDATE",
            period,
            now,
        )
        .fetch_all(&mut **tx)
        .await
        .map_err(storage_error("taste.clean_lock_intros"))?;

        let mut has_open = false;
        for intro in intros {
            if intro.expired {
                sqlx::query!("DELETE FROM taste_introductions WHERE id = $1", intro.id)
                    .execute(&mut **tx)
                    .await
                    .map_err(storage_error("taste.clean_delete_expired_intro"))?;
            } else {
                has_open = true;
                sqlx::query!(
                    "DELETE FROM taste_introduction_scores WHERE introduction_id = $1",
                    intro.id,
                )
                .execute(&mut **tx)
                .await
                .map_err(storage_error("taste.clean_delete_open_score"))?;

                sqlx::query!(
                    "DELETE FROM taste_introduction_sides
                     WHERE introduction_id = $1 AND membership_id = $2",
                    intro.id,
                    period,
                )
                .execute(&mut **tx)
                .await
                .map_err(storage_error("taste.clean_delete_own_side"))?;
            }
        }

        if has_open {
            return Ok(false);
        }

        sqlx::query!("DELETE FROM taste_memberships WHERE id = $1", period)
            .execute(&mut **tx)
            .await
            .map_err(storage_error("taste.clean_delete_period"))?;

        sqlx::query!(
            "DELETE FROM taste_adult_answers
             WHERE user_id = $1
               AND answer = 'confirmed'
               AND NOT EXISTS (
                   SELECT 1 FROM taste_memberships WHERE user_id = $1
               )",
            user.0,
        )
        .execute(&mut **tx)
        .await
        .map_err(storage_error("taste.clean_delete_confirmed_adult"))?;

        Ok(true)
    }

    async fn expired_open_introductions(
        &self,
        tx: &mut PgTx,
        now: OffsetDateTime,
        after: Option<Uuid>,
        limit: usize,
    ) -> Result<Vec<ExpiredIntroduction>, StorageError> {
        let limit = i64::try_from(limit).map_err(|_| StorageError)?;
        let rows = sqlx::query!(
            "SELECT i.id, i.user_a, i.user_b
             FROM taste_introductions i
             WHERE i.closes_at <= $1
               AND ($2::uuid IS NULL OR i.id > $2)
               AND NOT EXISTS (
                   SELECT 1 FROM taste_matches m
                   WHERE m.user_a = i.user_a AND m.user_b = i.user_b
               )
               AND NOT EXISTS (
                   SELECT 1 FROM taste_memberships m
                   WHERE m.id IN (i.membership_a, i.membership_b)
                     AND m.left_at IS NOT NULL
               )
               AND (
                   (i.membership_a IS NULL OR i.membership_b IS NULL)
                   OR EXISTS (
                       SELECT 1 FROM taste_introduction_sides s WHERE s.introduction_id = i.id
                   )
                   OR EXISTS (
                       SELECT 1 FROM taste_introduction_scores sc WHERE sc.introduction_id = i.id
                   )
                   OR EXISTS (
                       SELECT 1 FROM taste_introduction_likes l WHERE l.introduction_id = i.id
                   )
               )
             ORDER BY i.id ASC
             LIMIT $3",
            now,
            after,
            limit,
        )
        .fetch_all(&mut **tx)
        .await
        .map_err(storage_error("taste.expired_open_introductions"))?;

        Ok(rows
            .into_iter()
            .map(|r| ExpiredIntroduction {
                id: r.id,
                user_a: UserId(r.user_a),
                user_b: UserId(r.user_b),
            })
            .collect())
    }

    async fn clean_expired_introduction(
        &self,
        tx: &mut PgTx,
        introduction_id: Uuid,
        now: OffsetDateTime,
    ) -> Result<(), StorageError> {
        let row = sqlx::query!(
            "SELECT
                 (m_a.id IS NOT NULL AND m_a.left_at IS NULL
                  AND m_b.id IS NOT NULL AND m_b.left_at IS NULL) AS \"both_open!\"
             FROM taste_introductions i
             LEFT JOIN taste_memberships m_a ON m_a.id = i.membership_a
             LEFT JOIN taste_memberships m_b ON m_b.id = i.membership_b
             WHERE i.id = $1
               AND i.closes_at <= $2
               AND NOT EXISTS (
                   SELECT 1 FROM taste_matches m
                   WHERE m.user_a = i.user_a AND m.user_b = i.user_b
               )
             FOR UPDATE OF i",
            introduction_id,
            now,
        )
        .fetch_optional(&mut **tx)
        .await
        .map_err(storage_error("taste.clean_lock_expired_intro"))?;

        let Some(row) = row else {
            return Ok(());
        };

        if row.both_open {
            sqlx::query!(
                "DELETE FROM taste_introduction_scores WHERE introduction_id = $1 /* open pair */",
                introduction_id,
            )
            .execute(&mut **tx)
            .await
            .map_err(storage_error("taste.clean_open_intro_scores"))?;

            sqlx::query!(
                "DELETE FROM taste_introduction_likes WHERE introduction_id = $1 /* open pair */",
                introduction_id,
            )
            .execute(&mut **tx)
            .await
            .map_err(storage_error("taste.clean_open_intro_likes"))?;

            sqlx::query!(
                "DELETE FROM taste_introduction_sides WHERE introduction_id = $1 /* open pair */",
                introduction_id,
            )
            .execute(&mut **tx)
            .await
            .map_err(storage_error("taste.clean_open_intro_sides"))?;
        } else {
            sqlx::query!(
                "DELETE FROM taste_introductions WHERE id = $1 /* not both open */",
                introduction_id,
            )
            .execute(&mut **tx)
            .await
            .map_err(storage_error("taste.clean_delete_unopen_intro"))?;
        }

        Ok(())
    }
}
