use std::{
    collections::{BTreeMap, HashMap, HashSet},
    future::Future,
};

use sqlx::types::Uuid;

use super::TasteError;
use crate::modules::uow::{EligibilityBarrier, StorageError, UnitOfWork};

/// Picture bytes and media type served for a non-withdrawn card (`ADR-066`).
#[derive(Clone, PartialEq, Eq)]
pub struct Picture {
    pub media_type: String,
    pub bytes: Vec<u8>,
}

impl std::fmt::Debug for Picture {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Picture([redacted])")
    }
}

/// Read-only port for card pictures (`SOL-019`).
pub trait TastePictures<Tx: Send>: Send + Sync {
    fn picture(
        &self,
        tx: &mut Tx,
        hash: [u8; 32],
    ) -> impl Future<Output = Result<Option<Picture>, StorageError>> + Send;
}

/// Plain-read application service for serving card pictures (`ADR-066`).
pub struct PictureService<U, R> {
    uow: U,
    repo: R,
}

impl<U, R> PictureService<U, R>
where
    U: UnitOfWork,
    R: TastePictures<U::Tx>,
{
    pub fn new(uow: U, repo: R) -> Self {
        Self { uow, repo }
    }

    /// Reads the picture for `hash` only when at least one non-withdrawn card uses it.
    pub async fn picture(&self, hash: [u8; 32]) -> Result<Option<Picture>, TasteError> {
        let mut tx = self.uow.begin().await?;
        let picture = self.repo.picture(&mut tx, hash).await?;
        self.uow.commit(tx).await?;
        Ok(picture)
    }
}

/// Validated card and picture entry ready to be imported into PostgreSQL.
#[derive(Clone, PartialEq, Eq)]
pub struct ImportCard {
    pub entry_number: usize,
    pub id: Uuid,
    pub position: i32,
    pub language: String,
    pub description: String,
    pub picture_hash: [u8; 32],
    pub media_type: String,
    pub picture_bytes: Vec<u8>,
    pub rights: String,
    pub withdrawn: bool,
}

impl std::fmt::Debug for ImportCard {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("ImportCard([redacted])")
    }
}

/// Existing card state loaded under lock during deck import.
#[derive(Clone, PartialEq, Eq)]
pub struct ExistingCard {
    pub id: Uuid,
    pub position: i32,
    pub language: String,
    pub description: String,
    pub picture_hash: Vec<u8>,
    pub rights_record: String,
    pub withdrawn: bool,
}

impl std::fmt::Debug for ExistingCard {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("ExistingCard([redacted])")
    }
}

/// Counts emitted by `matching-cards` (`SEC-001`: counts only, no IDs or content).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ImportCounts {
    pub inserted: usize,
    pub updated: usize,
    pub withdrawn: usize,
    pub pictures: usize,
}

/// Errors returned when importing cards into the database (never echoes taste content or IDs).
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum CardImportError {
    #[error("card at position {position}: a withdrawn card cannot be restored; use a new ID")]
    WithdrawnCard { position: i32 },
    #[error("entry {entry}: cannot change picture of a card that already has answers")]
    PictureLockedByAnswers { entry: usize },
    #[error("entry {entry}: target position is already used by another existing card")]
    PositionTaken { entry: usize },
    #[error("no temporary card position available")]
    NoFreePosition,
    #[error(transparent)]
    Storage(#[from] StorageError),
}

/// Persistence port for importing cards and pictures inside one transaction.
pub trait TasteCardStore<Tx: Send>: Send + Sync {
    fn load_cards(
        &self,
        tx: &mut Tx,
    ) -> impl Future<Output = Result<Vec<ExistingCard>, StorageError>> + Send;

    fn has_answers(
        &self,
        tx: &mut Tx,
        card_id: Uuid,
    ) -> impl Future<Output = Result<bool, StorageError>> + Send;

    fn insert_picture(
        &self,
        tx: &mut Tx,
        hash: [u8; 32],
        media_type: &str,
        bytes: &[u8],
    ) -> impl Future<Output = Result<bool, StorageError>> + Send;

    fn move_position(
        &self,
        tx: &mut Tx,
        card_id: Uuid,
        position: i32,
    ) -> impl Future<Output = Result<(), StorageError>> + Send;

    fn upsert_card(
        &self,
        tx: &mut Tx,
        card: &ImportCard,
    ) -> impl Future<Output = Result<(), StorageError>> + Send;
}

/// Transactional deck-import use case executed under the shared eligibility barrier.
pub struct CardImportService<U, R, B> {
    uow: U,
    repo: R,
    barrier: B,
}

impl<U, R, B> CardImportService<U, R, B>
where
    U: UnitOfWork,
    R: TasteCardStore<U::Tx>,
    B: EligibilityBarrier<U::Tx>,
{
    pub fn new(uow: U, repo: R, barrier: B) -> Self {
        Self { uow, repo, barrier }
    }

    pub async fn import(&self, cards: &[ImportCard]) -> Result<ImportCounts, CardImportError> {
        let mut tx = self.uow.begin().await?;
        self.barrier.lock_shared(&mut tx).await?;

        let existing = self.repo.load_cards(&mut tx).await?;
        let existing_by_id: HashMap<Uuid, &ExistingCard> =
            existing.iter().map(|card| (card.id, card)).collect();

        let mut sorted: Vec<&ImportCard> = cards.iter().collect();
        sorted.sort_unstable_by_key(|card| card.id);

        self.validate_against_existing(&mut tx, &sorted, &existing, &existing_by_id)
            .await?;

        let mut counts = ImportCounts {
            pictures: self.insert_pictures(&mut tx, cards).await?,
            ..ImportCounts::default()
        };
        self.free_changing_positions(&mut tx, &sorted, &existing, &existing_by_id)
            .await?;
        self.apply_card_changes(&mut tx, &sorted, &existing_by_id, &mut counts)
            .await?;

        self.uow.commit(tx).await?;
        Ok(counts)
    }

    async fn validate_against_existing(
        &self,
        tx: &mut U::Tx,
        sorted: &[&ImportCard],
        existing: &[ExistingCard],
        existing_by_id: &HashMap<Uuid, &ExistingCard>,
    ) -> Result<(), CardImportError> {
        let imported_ids: HashSet<Uuid> = sorted.iter().map(|card| card.id).collect();
        let untouched_positions: HashSet<i32> = existing
            .iter()
            .filter(|card| !imported_ids.contains(&card.id))
            .map(|card| card.position)
            .collect();
        for card in sorted {
            if existing_by_id
                .get(&card.id)
                .is_some_and(|prev| prev.withdrawn)
                && !card.withdrawn
            {
                return Err(CardImportError::WithdrawnCard {
                    position: card.position,
                });
            }
            if untouched_positions.contains(&card.position) {
                return Err(CardImportError::PositionTaken {
                    entry: card.entry_number,
                });
            }
            if let Some(prev) = existing_by_id.get(&card.id)
                && prev.picture_hash.as_slice() != card.picture_hash.as_slice()
                && self.repo.has_answers(tx, card.id).await?
            {
                return Err(CardImportError::PictureLockedByAnswers {
                    entry: card.entry_number,
                });
            }
        }
        Ok(())
    }

    async fn insert_pictures(
        &self,
        tx: &mut U::Tx,
        cards: &[ImportCard],
    ) -> Result<usize, CardImportError> {
        let mut by_hash = BTreeMap::new();
        for card in cards {
            by_hash.entry(card.picture_hash).or_insert(card);
        }
        let mut inserted = 0;
        for card in by_hash.into_values() {
            if self
                .repo
                .insert_picture(tx, card.picture_hash, &card.media_type, &card.picture_bytes)
                .await?
            {
                inserted += 1;
            }
        }
        Ok(inserted)
    }

    async fn free_changing_positions(
        &self,
        tx: &mut U::Tx,
        sorted: &[&ImportCard],
        existing: &[ExistingCard],
        existing_by_id: &HashMap<Uuid, &ExistingCard>,
    ) -> Result<(), CardImportError> {
        let mut used_positions: HashSet<i32> = existing.iter().map(|c| c.position).collect();
        for card in sorted {
            used_positions.insert(card.position);
        }
        let max_pos = used_positions.iter().copied().max().unwrap_or(0);
        let mut cursor = if max_pos == i32::MAX { 1 } else { max_pos + 1 };

        // Free occupied positions before applying updates/inserts so swapped positions succeed
        // against the immediate UNIQUE constraint on taste_cards(position).
        for card in sorted {
            if let Some(prev) = existing_by_id.get(&card.id)
                && prev.position != card.position
            {
                let temp = next_free_position(&mut used_positions, &mut cursor)?;
                self.repo.move_position(tx, card.id, temp).await?;
            }
        }
        Ok(())
    }

    async fn apply_card_changes(
        &self,
        tx: &mut U::Tx,
        sorted: &[&ImportCard],
        existing_by_id: &HashMap<Uuid, &ExistingCard>,
        counts: &mut ImportCounts,
    ) -> Result<(), CardImportError> {
        for card in sorted {
            match existing_by_id.get(&card.id) {
                None => {
                    self.repo.upsert_card(tx, card).await?;
                    counts.inserted += 1;
                    if card.withdrawn {
                        counts.withdrawn += 1;
                    }
                }
                Some(prev) => {
                    let newly_withdrawn = card.withdrawn && !prev.withdrawn;
                    let other_changed = prev.position != card.position
                        || prev.language != card.language
                        || prev.description != card.description
                        || prev.picture_hash.as_slice() != card.picture_hash.as_slice()
                        || prev.rights_record != card.rights;
                    if newly_withdrawn || other_changed {
                        self.repo.upsert_card(tx, card).await?;
                    }
                    if other_changed {
                        counts.updated += 1;
                    }
                    if newly_withdrawn {
                        counts.withdrawn += 1;
                    }
                }
            }
        }
        Ok(())
    }
}

fn next_free_position(used: &mut HashSet<i32>, cursor: &mut i32) -> Result<i32, CardImportError> {
    for _ in 0..=used.len() {
        let candidate = *cursor;
        *cursor = if candidate == i32::MAX {
            1
        } else {
            candidate + 1
        };
        if candidate > 0 && used.insert(candidate) {
            return Ok(candidate);
        }
    }
    Err(CardImportError::NoFreePosition)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn picture_and_import_card_debug_are_redacted() {
        let pic = Picture {
            media_type: "image/webp".into(),
            bytes: b"RIFF1234WEBP".to_vec(),
        };
        let debug = format!("{pic:?}");
        assert_eq!(debug, "Picture([redacted])");
        assert!(!debug.contains("webp") && !debug.contains("RIFF"));

        let card = ImportCard {
            entry_number: 1,
            id: Uuid::nil(),
            position: 1,
            language: "en".into(),
            description: "secret caption".into(),
            picture_hash: [7_u8; 32],
            media_type: "image/jpeg".into(),
            picture_bytes: vec![0xFF, 0xD8, 0xFF],
            rights: "CC0 source".into(),
            withdrawn: false,
        };
        let card_debug = format!("{card:?}");
        assert_eq!(card_debug, "ImportCard([redacted])");
        assert!(!card_debug.contains("secret") && !card_debug.contains("CC0"));
    }
}
