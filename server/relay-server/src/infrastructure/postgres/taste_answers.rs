use crate::{
    infrastructure::postgres::{PgTx, failure::storage_error, taste::PgTasteRepository},
    modules::{
        taste::{Answer, AnswerStatus, Card, SavedAnswer, TasteAnswersReader, TasteAnswersWriter},
        uow::StorageError,
    },
};
use relay_domain::{DeviceId, UserId};
use sqlx::types::Uuid;

impl TasteAnswersReader<PgTx> for PgTasteRepository {
    async fn deck(
        &self,
        tx: &mut PgTx,
        language: &str,
        after: i32,
        limit: i64,
    ) -> Result<Vec<Card>, StorageError> {
        let rows = sqlx::query!("SELECT id, position, description, picture_hash FROM taste_cards WHERE language = $1 AND withdrawn_at IS NULL AND position > $2 ORDER BY position LIMIT $3", language, after, limit)
            .fetch_all(&mut **tx).await.map_err(storage_error("taste.deck"))?;
        Ok(rows
            .into_iter()
            .map(|r| Card {
                id: r.id,
                position: r.position,
                description: r.description,
                picture_hash: r.picture_hash,
            })
            .collect())
    }

    async fn answers(
        &self,
        tx: &mut PgTx,
        membership: Uuid,
        after: Option<Uuid>,
        limit: i64,
    ) -> Result<Vec<SavedAnswer>, StorageError> {
        let rows = sqlx::query!("SELECT card_id, answer, tone FROM taste_answers WHERE membership_id = $1 AND ($2::uuid IS NULL OR card_id > $2) ORDER BY card_id LIMIT $3", membership, after, limit)
            .fetch_all(&mut **tx).await.map_err(storage_error("taste.answers"))?;
        Ok(rows
            .into_iter()
            .map(|r| SavedAnswer {
                card_id: r.card_id,
                answer: r.answer,
                tone: r.tone,
            })
            .collect())
    }
}

impl TasteAnswersWriter<PgTx> for PgTasteRepository {
    async fn lock_device(
        &self,
        tx: &mut PgTx,
        user: UserId,
        device: DeviceId,
    ) -> Result<bool, StorageError> {
        Ok(sqlx::query_scalar!("SELECT id FROM devices WHERE id = $1 AND user_id = $2 AND revoked_at IS NULL FOR SHARE", device.0, user.0)
            .fetch_optional(&mut **tx).await.map_err(storage_error("taste.device"))?.is_some())
    }

    async fn save(
        &self,
        tx: &mut PgTx,
        membership: Uuid,
        device: DeviceId,
        language: &str,
        item: &Answer,
    ) -> Result<AnswerStatus, StorageError> {
        let card = sqlx::query_scalar!("SELECT id FROM taste_cards WHERE id = $1 AND language = $2 AND withdrawn_at IS NULL FOR SHARE", item.card_id, language)
            .fetch_optional(&mut **tx).await.map_err(storage_error("taste.card"))?;
        if card.is_none() {
            return Ok(AnswerStatus::Gone);
        }
        let revision = sqlx::query_scalar!("SELECT revision FROM taste_answer_revisions WHERE membership_id = $1 AND card_id = $2 AND device_id = $3 FOR UPDATE", membership, item.card_id, device.0)
            .fetch_optional(&mut **tx).await.map_err(storage_error("taste.revision"))?;
        if revision.is_some_and(|previous| previous >= item.revision) {
            return Ok(AnswerStatus::Unchanged);
        }
        sqlx::query!("INSERT INTO taste_answers (membership_id, card_id, answer, tone, answered_at) VALUES ($1, $2, $3, $4, now()) ON CONFLICT (membership_id, card_id) DO UPDATE SET answer = EXCLUDED.answer, tone = EXCLUDED.tone, answered_at = EXCLUDED.answered_at", membership, item.card_id, item.answer, item.tone)
            .execute(&mut **tx).await.map_err(storage_error("taste.save"))?;
        sqlx::query!("INSERT INTO taste_answer_revisions (membership_id, card_id, device_id, revision) VALUES ($1, $2, $3, $4) ON CONFLICT (membership_id, card_id, device_id) DO UPDATE SET revision = EXCLUDED.revision", membership, item.card_id, device.0, item.revision)
            .execute(&mut **tx).await.map_err(storage_error("taste.save_revision"))?;
        Ok(AnswerStatus::Saved)
    }
}
