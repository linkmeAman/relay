use super::{
    Conversation, ConversationRepository, ConversationSummary, ConversationsError,
    CreateDirectError, DirectKey,
};
use crate::modules::uow::UnitOfWork;
use relay_domain::{ConversationId, IdGenerator, UserId};

pub struct ConversationsService<U, R, I> {
    uow: U,
    repo: R,
    ids: I,
}
impl<U: UnitOfWork, R: ConversationRepository<U::Tx>, I: IdGenerator + Send + Sync>
    ConversationsService<U, R, I>
{
    pub fn new(uow: U, repo: R, ids: I) -> Self {
        Self { uow, repo, ids }
    }
    pub async fn open_direct(
        &self,
        caller: UserId,
        peer: UserId,
    ) -> Result<(Conversation, bool), ConversationsError> {
        let key = DirectKey::new(caller, peer)?;
        let mut tx = self.uow.begin().await?;
        let result = if let Some(found) = self.repo.find_direct(&mut tx, &key).await? {
            (found, false)
        } else {
            match self
                .repo
                .create_direct(
                    &mut tx,
                    ConversationId(self.ids.new_id()),
                    &key,
                    caller,
                    peer,
                )
                .await
            {
                Ok(created) => (created, true),
                Err(CreateDirectError::AlreadyExists) => (
                    self.repo.find_direct(&mut tx, &key).await?.ok_or(
                        ConversationsError::Storage(crate::modules::uow::StorageError),
                    )?,
                    false,
                ),
                Err(CreateDirectError::Storage(error)) => return Err(error.into()),
            }
        };
        self.uow.commit(tx).await?;
        Ok(result)
    }
    pub async fn list(
        &self,
        caller: UserId,
        limit: i64,
    ) -> Result<Vec<ConversationSummary>, ConversationsError> {
        let mut tx = self.uow.begin().await?;
        let rows = self.repo.list_for_user(&mut tx, caller, limit).await?;
        self.uow.commit(tx).await?;
        Ok(rows)
    }
    pub async fn require_member(
        &self,
        tx: &mut U::Tx,
        id: ConversationId,
        user: UserId,
    ) -> Result<(), ConversationsError> {
        if self.repo.is_member(tx, id, user).await? {
            Ok(())
        } else {
            Err(ConversationsError::NotFound)
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use crate::modules::{conversations::ConversationKind, uow::StorageError};
    use relay_domain::UuidV7Generator;
    use std::sync::Mutex;
    use time::OffsetDateTime;
    use uuid::Uuid;

    struct Uow;
    impl UnitOfWork for Uow {
        type Tx = ();
        async fn begin(&self) -> Result<(), StorageError> {
            Ok(())
        }
        async fn commit(&self, _: ()) -> Result<(), StorageError> {
            Ok(())
        }
    }
    #[derive(Default)]
    struct Repo {
        row: Mutex<Option<Conversation>>,
        race: bool,
    }
    impl ConversationRepository<()> for Repo {
        async fn next_sequence(
            &self,
            _: &mut (),
            _: ConversationId,
        ) -> Result<relay_domain::SequenceNumber, StorageError> {
            Err(StorageError)
        }
        async fn find_direct(
            &self,
            _: &mut (),
            _: &DirectKey,
        ) -> Result<Option<Conversation>, StorageError> {
            Ok(self.row.lock().unwrap().clone())
        }
        async fn create_direct(
            &self,
            _: &mut (),
            id: ConversationId,
            key: &DirectKey,
            _: UserId,
            _: UserId,
        ) -> Result<Conversation, CreateDirectError> {
            let row = Conversation {
                id,
                kind: ConversationKind::Direct,
                direct_key: key.clone(),
                created_at: OffsetDateTime::UNIX_EPOCH,
            };
            *self.row.lock().unwrap() = Some(row.clone());
            if self.race {
                Err(CreateDirectError::AlreadyExists)
            } else {
                Ok(row)
            }
        }
        async fn members(
            &self,
            _: &mut (),
            _: ConversationId,
        ) -> Result<Vec<UserId>, StorageError> {
            Ok(vec![])
        }
        async fn is_member(
            &self,
            _: &mut (),
            _: ConversationId,
            _: UserId,
        ) -> Result<bool, StorageError> {
            Ok(false)
        }
        async fn list_for_user(
            &self,
            _: &mut (),
            _: UserId,
            _: i64,
        ) -> Result<Vec<ConversationSummary>, StorageError> {
            Ok(vec![])
        }
    }
    fn user(n: u128) -> UserId {
        UserId(Uuid::from_u128(n))
    }
    #[tokio::test]
    async fn create_then_find_and_reject_self_or_nonmember() {
        let svc = ConversationsService::new(Uow, Repo::default(), UuidV7Generator);
        let (first, created) = svc.open_direct(user(1), user(2)).await.unwrap();
        assert!(created);
        let (second, created) = svc.open_direct(user(2), user(1)).await.unwrap();
        assert!(!created);
        assert_eq!(first, second);
        assert_eq!(
            svc.open_direct(user(1), user(1)).await,
            Err(ConversationsError::SelfPair)
        );
        assert_eq!(
            svc.require_member(&mut (), first.id, user(3)).await,
            Err(ConversationsError::NotFound)
        );
    }
    #[tokio::test]
    async fn concurrent_insert_returns_winner() {
        let svc = ConversationsService::new(
            Uow,
            Repo {
                race: true,
                ..Repo::default()
            },
            UuidV7Generator,
        );
        let (winner, created) = svc.open_direct(user(1), user(2)).await.unwrap();
        assert!(!created);
        assert_eq!(svc.repo.row.lock().unwrap().as_ref(), Some(&winner));
    }
}
