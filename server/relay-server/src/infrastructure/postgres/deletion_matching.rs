//! Adapter joining the owners' account-removal operations.
use relay_domain::{SystemClock, UserId};

use crate::{
    infrastructure::postgres::{
        PgTx, PgUnitOfWork, conversations::PgConversationRepository, taste::PgTasteRepository,
        users::PgUserRepository,
    },
    modules::{
        conversations::ContactStopRemoval, deletion::RemovalMatching, taste::TasteRemoval,
        uow::StorageError,
    },
};
use sqlx::PgPool;

type Taste = TasteRemoval<
    PgUnitOfWork,
    PgTasteRepository,
    PgConversationRepository,
    PgUserRepository,
    SystemClock,
>;

/// Removes the stops and the Memes data of one deleted person.
pub struct PgRemovalMatching(Taste);

impl PgRemovalMatching {
    pub fn new(pool: PgPool) -> Self {
        Self(TasteRemoval::new(
            PgUnitOfWork::new(pool.clone()),
            PgTasteRepository,
            PgConversationRepository,
            PgUserRepository::new(pool),
            SystemClock,
        ))
    }
}

impl RemovalMatching<PgTx> for PgRemovalMatching {
    async fn remove_all(&self, tx: &mut PgTx, user: UserId) -> Result<(), StorageError> {
        PgConversationRepository.remove_stops_of(tx, user).await?;
        self.0.remove_all(tx, user).await.map_err(|_| StorageError)
    }

    async fn left(&self, tx: &mut PgTx, user: UserId) -> Result<bool, StorageError> {
        Ok(PgConversationRepository.stops_left(tx, user).await? > 0
            || self.0.left_over(tx, user).await.map_err(|_| StorageError)? > 0)
    }
}
