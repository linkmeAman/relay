//! Taste-owned PostgreSQL writes (ARC-022).
use crate::{
    infrastructure::postgres::{PgTx, failure::storage_error},
    modules::{
        taste::{CONSENT_VERSION, Membership, Profile, TasteReader, TasteWriter},
        uow::StorageError,
    },
};
use relay_domain::UserId;
use sqlx::types::Uuid;

pub struct PgTasteRepository;

impl TasteReader<PgTx> for PgTasteRepository {
    async fn refused(&self, tx: &mut PgTx, user: UserId) -> Result<bool, StorageError> {
        let row = sqlx::query_scalar!(
            "SELECT answer FROM taste_adult_answers WHERE user_id = $1",
            user.0
        )
        .fetch_optional(&mut **tx)
        .await
        .map_err(storage_error("taste.refused"))?;
        Ok(row.as_deref() == Some("refused"))
    }
    async fn membership(
        &self,
        tx: &mut PgTx,
        user: UserId,
    ) -> Result<Option<Membership>, StorageError> {
        let row = sqlx::query!("SELECT id, nickname, city, language, intent, humour_tags, introductions_enabled, paused, generation FROM taste_memberships WHERE user_id = $1 AND left_at IS NULL", user.0)
            .fetch_optional(&mut **tx).await.map_err(storage_error("taste.membership"))?;
        Ok(row.map(|r| Membership {
            id: r.id,
            profile: Profile {
                nickname: r.nickname,
                city: r.city,
                language: r.language,
                intent: r.intent,
                humour_tags: r.humour_tags,
            },
            introductions: r.introductions_enabled,
            paused: r.paused,
            generation: r.generation,
        }))
    }
    async fn newest(&self, tx: &mut PgTx, user: UserId) -> Result<Option<Uuid>, StorageError> {
        sqlx::query_scalar!("SELECT id FROM taste_memberships WHERE user_id = $1 ORDER BY joined_at DESC, id DESC LIMIT 1", user.0)
            .fetch_optional(&mut **tx).await.map_err(storage_error("taste.newest"))
    }
}

impl TasteWriter<PgTx> for PgTasteRepository {
    async fn answer(&self, tx: &mut PgTx, user: UserId, refused: bool) -> Result<(), StorageError> {
        let answer = if refused { "refused" } else { "confirmed" };
        sqlx::query!("INSERT INTO taste_adult_answers (user_id, answer, answered_at) VALUES ($1, $2, now()) ON CONFLICT (user_id) DO UPDATE SET answer = EXCLUDED.answer, answered_at = EXCLUDED.answered_at WHERE taste_adult_answers.answer <> 'refused' AND taste_adult_answers.answer <> EXCLUDED.answer", user.0, answer)
            .execute(&mut **tx).await.map_err(storage_error("taste.answer"))?;
        Ok(())
    }
    async fn insert(
        &self,
        tx: &mut PgTx,
        user: UserId,
        id: Uuid,
        profile: &Profile,
        introductions: bool,
    ) -> Result<Membership, StorageError> {
        sqlx::query!("INSERT INTO taste_memberships (id, user_id, nickname, city, language, intent, humour_tags, consent_version, consented_at, introductions_enabled, paused, generation, joined_at) VALUES ($1, $2, $3, $4, $5, $6, $7, $8, now(), $9, false, 0, GREATEST(now(), COALESCE((SELECT max(joined_at) + interval '1 microsecond' FROM taste_memberships WHERE user_id = $2), now())))", id, user.0, profile.nickname, profile.city, profile.language, profile.intent, &profile.humour_tags, CONSENT_VERSION, introductions)
            .execute(&mut **tx).await.map_err(storage_error("taste.insert"))?;
        Ok(Membership {
            id,
            profile: profile.clone(),
            introductions,
            paused: false,
            generation: 0,
        })
    }
    async fn update(
        &self,
        tx: &mut PgTx,
        user: UserId,
        member: &Membership,
    ) -> Result<(), StorageError> {
        sqlx::query!("UPDATE taste_memberships SET nickname = $3, city = $4, language = $5, intent = $6, humour_tags = $7, introductions_enabled = $8, paused = $9, generation = $10 WHERE user_id = $1 AND id = $2 AND left_at IS NULL", user.0, member.id, member.profile.nickname, member.profile.city, member.profile.language, member.profile.intent, &member.profile.humour_tags, member.introductions, member.paused, member.generation)
            .execute(&mut **tx).await.map_err(storage_error("taste.update"))?;
        Ok(())
    }
    async fn leave(&self, tx: &mut PgTx, user: UserId, id: Uuid) -> Result<bool, StorageError> {
        let result = sqlx::query!("UPDATE taste_memberships SET left_at = COALESCE(left_at, GREATEST(now(), joined_at)), generation = generation + CASE WHEN left_at IS NULL THEN 1 ELSE 0 END WHERE user_id = $1 AND id = $2", user.0, id)
            .execute(&mut **tx).await.map_err(storage_error("taste.leave"))?;
        Ok(result.rows_affected() != 0)
    }
}
