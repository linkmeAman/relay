//! PostgreSQL adapter for taste pictures and deck import (ADR-066, ARC-022).
use sqlx::types::Uuid;

use crate::{
    infrastructure::postgres::{PgTx, failure::storage_error, taste::PgTasteRepository},
    modules::{
        taste::{ExistingCard, ImportCard, Picture, TasteCardStore, TastePictures},
        uow::StorageError,
    },
};

impl TastePictures<PgTx> for PgTasteRepository {
    async fn picture(
        &self,
        tx: &mut PgTx,
        hash: [u8; 32],
    ) -> Result<Option<Picture>, StorageError> {
        let row = sqlx::query!(
            "SELECT p.media_type, p.bytes
             FROM taste_pictures p
             WHERE p.hash = $1
               AND EXISTS (
                   SELECT 1
                   FROM taste_cards c
                   WHERE c.picture_hash = p.hash
                     AND c.withdrawn_at IS NULL
               )",
            &hash[..]
        )
        .fetch_optional(&mut **tx)
        .await
        .map_err(storage_error("taste.picture"))?;
        Ok(row.map(|r| Picture {
            media_type: r.media_type,
            bytes: r.bytes,
        }))
    }
}

impl TasteCardStore<PgTx> for PgTasteRepository {
    async fn load_cards(&self, tx: &mut PgTx) -> Result<Vec<ExistingCard>, StorageError> {
        sqlx::query!("LOCK TABLE taste_cards IN SHARE ROW EXCLUSIVE MODE")
            .execute(&mut **tx)
            .await
            .map_err(storage_error("taste.cards_import_lock"))?;
        let rows = sqlx::query!(
            "SELECT id, position, language, description, picture_hash, rights_record, (withdrawn_at IS NOT NULL) AS \"withdrawn!\"
             FROM taste_cards
             ORDER BY id
             FOR UPDATE"
        )
        .fetch_all(&mut **tx)
        .await
        .map_err(storage_error("taste.cards_load"))?;
        Ok(rows
            .into_iter()
            .map(|r| ExistingCard {
                id: r.id,
                position: r.position,
                language: r.language,
                description: r.description,
                picture_hash: r.picture_hash,
                rights_record: r.rights_record,
                withdrawn: r.withdrawn,
            })
            .collect())
    }

    async fn has_answers(&self, tx: &mut PgTx, card_id: Uuid) -> Result<bool, StorageError> {
        sqlx::query_scalar!(
            "SELECT EXISTS (SELECT 1 FROM taste_answers WHERE card_id = $1) AS \"has!\"",
            card_id
        )
        .fetch_one(&mut **tx)
        .await
        .map_err(storage_error("taste.card_has_answers"))
    }

    async fn insert_picture(
        &self,
        tx: &mut PgTx,
        hash: [u8; 32],
        media_type: &str,
        bytes: &[u8],
    ) -> Result<bool, StorageError> {
        let result = sqlx::query!(
            "INSERT INTO taste_pictures (hash, media_type, bytes)
             VALUES ($1, $2, $3)
             ON CONFLICT (hash) DO NOTHING",
            &hash[..],
            media_type,
            bytes
        )
        .execute(&mut **tx)
        .await
        .map_err(storage_error("taste.picture_insert"))?;
        Ok(result.rows_affected() != 0)
    }

    async fn move_position(
        &self,
        tx: &mut PgTx,
        card_id: Uuid,
        position: i32,
    ) -> Result<(), StorageError> {
        sqlx::query!(
            "UPDATE taste_cards SET position = $2 WHERE id = $1",
            card_id,
            position
        )
        .execute(&mut **tx)
        .await
        .map_err(storage_error("taste.card_move_position"))?;
        Ok(())
    }

    async fn upsert_card(&self, tx: &mut PgTx, card: &ImportCard) -> Result<(), StorageError> {
        sqlx::query!(
            "INSERT INTO taste_cards (id, position, language, description, picture_hash, rights_record, withdrawn_at)
             VALUES ($1, $2, $3, $4, $5, $6, CASE WHEN $7::boolean THEN now() ELSE NULL END)
             ON CONFLICT (id) DO UPDATE SET
                 position = EXCLUDED.position,
                 language = EXCLUDED.language,
                 description = EXCLUDED.description,
                 picture_hash = EXCLUDED.picture_hash,
                 rights_record = EXCLUDED.rights_record,
                 withdrawn_at = CASE
                     WHEN $7 THEN COALESCE(taste_cards.withdrawn_at, now())
                     ELSE NULL
                 END",
            card.id,
            card.position,
            card.language,
            card.description,
            &card.picture_hash[..],
            card.rights,
            card.withdrawn,
        )
        .execute(&mut **tx)
        .await
        .map_err(storage_error("taste.card_upsert"))?;
        Ok(())
    }
}
