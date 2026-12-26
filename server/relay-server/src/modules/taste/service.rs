use super::{
    AdultAnswer, CONSENT_VERSION, JoinOutcome, Membership, Profile, TasteError, TasteReader,
    TasteWriter,
};
use crate::modules::{
    uow::{EligibilityBarrier, StorageError, UnitOfWork},
    users::{UserRepository, UserService},
};
use relay_domain::{IdGenerator, UserId};
use sqlx::types::Uuid;

pub struct TasteService<U: UnitOfWork, R, B, US, I> {
    ids: I,
    uow: U,
    repo: R,
    barrier: B,
    users: UserService<US, U::Tx>,
}

impl<U, R, B, US, I> TasteService<U, R, B, US, I>
where
    U: UnitOfWork,
    R: TasteReader<U::Tx> + TasteWriter<U::Tx>,
    I: IdGenerator + Send + Sync,
    B: EligibilityBarrier<U::Tx>,
    US: UserRepository<U::Tx>,
{
    pub fn new(uow: U, repo: R, barrier: B, users: UserService<US, U::Tx>, ids: I) -> Self {
        Self {
            ids,
            uow,
            repo,
            barrier,
            users,
        }
    }
    async fn begin(&self, user: UserId) -> Result<U::Tx, TasteError> {
        let mut tx = self.uow.begin().await?;
        self.barrier.lock_shared(&mut tx).await?;
        if self
            .users
            .lock_active(&mut tx, user)
            .await
            .map_err(|_| StorageError)?
            .is_none()
        {
            return Err(TasteError::NotFound);
        }
        Ok(tx)
    }
    pub async fn join(
        &self,
        user: UserId,
        after: Option<Uuid>,
        answer: AdultAnswer,
        consent: &str,
        introductions: bool,
        profile: Profile,
    ) -> Result<JoinOutcome, TasteError> {
        let mut tx = self.begin(user).await?;
        if self.repo.refused(&mut tx, user).await? || answer == AdultAnswer::Refused {
            self.repo.answer(&mut tx, user, true).await?;
            if let Some(member) = self.repo.membership(&mut tx, user).await? {
                self.repo.leave(&mut tx, user, member.id).await?;
            }
            self.uow.commit(tx).await?;
            return Ok(JoinOutcome::Refused);
        }
        if let Some(member) = self.repo.membership(&mut tx, user).await? {
            self.uow.commit(tx).await?;
            return Ok(JoinOutcome::Joined(member));
        }
        let newest = self.repo.newest(&mut tx, user).await?;
        if newest != after {
            return Ok(JoinOutcome::Stale { newest });
        }
        if consent != CONSENT_VERSION {
            return Err(TasteError::InvalidInput);
        }
        let profile = profile.validated()?;
        self.repo.answer(&mut tx, user, false).await?;
        let member = self
            .repo
            .insert(&mut tx, user, self.ids.new_id(), &profile, introductions)
            .await?;
        self.uow.commit(tx).await?;
        Ok(JoinOutcome::Joined(member))
    }
    pub async fn membership(&self, user: UserId) -> Result<Option<Membership>, TasteError> {
        if self
            .users
            .profile(user)
            .await
            .map_err(|_| StorageError)?
            .is_none()
        {
            return Err(TasteError::NotFound);
        }
        let mut tx = self.uow.begin().await?;
        let member = self.repo.membership(&mut tx, user).await?;
        self.uow.commit(tx).await?;
        Ok(member)
    }
    async fn change(
        &self,
        user: UserId,
        id: Uuid,
        expected_generation: i64,
        change: impl FnOnce(&mut Membership) -> Result<(), TasteError>,
    ) -> Result<Membership, TasteError> {
        let mut tx = self.begin(user).await?;
        let mut member = self
            .repo
            .membership(&mut tx, user)
            .await?
            .filter(|m| m.id == id)
            .ok_or(TasteError::NotMember)?;
        let old = member.clone();
        change(&mut member)?;
        if member != old {
            if old.generation != expected_generation {
                return Err(TasteError::Stale);
            }
            member.generation = member.generation.checked_add(1).ok_or(StorageError)?;
            self.repo.update(&mut tx, user, &member).await?;
        }
        self.uow.commit(tx).await?;
        Ok(member)
    }
    pub async fn update_profile(
        &self,
        user: UserId,
        id: Uuid,
        expected_generation: i64,
        profile: Profile,
    ) -> Result<Membership, TasteError> {
        self.change(user, id, expected_generation, |m| {
            m.profile = profile.validated()?;
            Ok(())
        })
        .await
    }
    pub async fn set_paused(
        &self,
        user: UserId,
        id: Uuid,
        expected_generation: i64,
        paused: bool,
    ) -> Result<Membership, TasteError> {
        self.change(user, id, expected_generation, |m| {
            m.paused = paused;
            Ok(())
        })
        .await
    }
    pub async fn set_introductions(
        &self,
        user: UserId,
        id: Uuid,
        expected_generation: i64,
        introductions: bool,
    ) -> Result<Membership, TasteError> {
        self.change(user, id, expected_generation, |m| {
            m.introductions = introductions;
            Ok(())
        })
        .await
    }
    pub async fn leave(&self, user: UserId, id: Uuid) -> Result<(), TasteError> {
        let mut tx = self.begin(user).await?;
        if !self.repo.leave(&mut tx, user, id).await? {
            return Err(TasteError::NotMember);
        }
        self.uow.commit(tx).await?;
        Ok(())
    }
}
