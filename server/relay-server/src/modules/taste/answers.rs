use super::TasteError;
use crate::modules::uow::StorageError;
use relay_domain::{DeviceId, UserId};
use sqlx::types::Uuid;
use std::future::Future;

#[derive(Clone, PartialEq, Eq)]
pub struct Card {
    pub id: Uuid,
    pub position: i32,
    pub description: String,
    pub picture_hash: Vec<u8>,
}

#[derive(Clone, PartialEq, Eq)]
pub struct Answer {
    pub card_id: Uuid,
    pub answer: String,
    pub tone: Option<String>,
    pub revision: i64,
}

#[derive(Clone, PartialEq, Eq)]
pub struct SavedAnswer {
    pub card_id: Uuid,
    pub answer: String,
    pub tone: Option<String>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum AnswerStatus {
    Saved,
    Unchanged,
    Gone,
}

#[derive(Clone, PartialEq, Eq)]
pub struct AnswerResult {
    pub card_id: Uuid,
    pub status: AnswerStatus,
}

#[derive(Clone, PartialEq, Eq)]
pub struct CardsPage {
    pub cards: Vec<Card>,
    pub next_after: Option<i32>,
}

#[derive(Clone, PartialEq, Eq)]
pub struct AnswersPage {
    pub answers: Vec<SavedAnswer>,
    pub next_after: Option<Uuid>,
}

macro_rules! redacted_debug {
    ($($ty:ty),+) => { $(impl std::fmt::Debug for $ty {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str(concat!(stringify!($ty), "([redacted])"))
        }
    })+ };
}
redacted_debug!(
    Card,
    Answer,
    SavedAnswer,
    AnswerStatus,
    AnswerResult,
    CardsPage,
    AnswersPage
);

pub trait TasteAnswersReader<Tx: Send>: Send + Sync {
    fn deck(
        &self,
        tx: &mut Tx,
        language: &str,
        after: i32,
        limit: i64,
    ) -> impl Future<Output = Result<Vec<Card>, StorageError>> + Send;
    fn answers(
        &self,
        tx: &mut Tx,
        membership: Uuid,
        after: Option<Uuid>,
        limit: i64,
    ) -> impl Future<Output = Result<Vec<SavedAnswer>, StorageError>> + Send;
}

pub trait TasteAnswersWriter<Tx: Send>: Send + Sync {
    fn lock_device(
        &self,
        tx: &mut Tx,
        user: UserId,
        device: DeviceId,
    ) -> impl Future<Output = Result<bool, StorageError>> + Send;
    fn save(
        &self,
        tx: &mut Tx,
        membership: Uuid,
        device: DeviceId,
        language: &str,
        item: &Answer,
    ) -> impl Future<Output = Result<AnswerStatus, StorageError>> + Send;
}

pub(super) fn validate(items: &[Answer]) -> Result<(), TasteError> {
    if items.len() > 50
        || items.iter().enumerate().any(|(i, item)| {
            item.revision < 1
                || !["like", "pass", "skip", "none"].contains(&item.answer.as_str())
                || item.tone.as_deref().is_some_and(|tone| {
                    item.answer != "like"
                        || !["so_me", "dark_but_funny", "sending_to_friend"].contains(&tone)
                })
                || items[..i]
                    .iter()
                    .any(|previous| previous.card_id == item.card_id)
        })
    {
        return Err(TasteError::InvalidInput);
    }
    Ok(())
}
