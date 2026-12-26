use super::{
    AdultAnswer, CONSENT_VERSION, JoinOutcome, Membership, Profile, TasteError, TasteReader,
    TasteWriter,
};
use crate::modules::{
    uow::{EligibilityBarrier, StorageError, UnitOfWork},
    users::{UserRepository, UserService},
};
use relay_domain::{DeviceId, IdGenerator, UserId};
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
        if consent != CONSENT_VERSION {
            return Err(TasteError::InvalidInput);
        }
        let profile = profile.validated()?;
        if let Some(member) = self.repo.membership(&mut tx, user).await? {
            self.uow.commit(tx).await?;
            return Ok(JoinOutcome::Joined(member));
        }
        let newest = self.repo.newest(&mut tx, user).await?;
        if newest != after {
            return Ok(JoinOutcome::Stale { newest });
        }
        self.repo.answer(&mut tx, user, false).await?;
        let member = self
            .repo
            .insert(&mut tx, user, self.ids.new_id(), &profile, introductions)
            .await?;
        self.uow.commit(tx).await?;
        Ok(JoinOutcome::Joined(member))
    }
    pub async fn membership(&self, user: UserId) -> Result<Option<Membership>, TasteError> {
        Ok(self.membership_overview(user).await?.membership)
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

impl<U, R, B, US, I> TasteService<U, R, B, US, I>
where
    U: UnitOfWork,
    R: TasteReader<U::Tx>,
    B: EligibilityBarrier<U::Tx>,
    US: UserRepository<U::Tx>,
{
    /// A plain read without the barrier or a row lock, for an account that is not deleted.
    async fn read_period(&self, user: UserId, id: Uuid) -> Result<(U::Tx, Membership), TasteError> {
        let mut tx = self.uow.begin().await?;
        let overview = self
            .repo
            .overview(&mut tx, user)
            .await?
            .ok_or(TasteError::NotFound)?;
        let member = overview
            .membership
            .filter(|m| m.id == id)
            .ok_or(TasteError::NotMember)?;
        Ok((tx, member))
    }

    pub async fn membership_overview(
        &self,
        user: UserId,
    ) -> Result<super::MembershipOverview, TasteError> {
        let mut tx = self.uow.begin().await?;
        let overview = self
            .repo
            .overview(&mut tx, user)
            .await?
            .ok_or(TasteError::NotFound)?;
        self.uow.commit(tx).await?;
        Ok(overview)
    }
}

impl<U, R, B, US, I> TasteService<U, R, B, US, I>
where
    U: UnitOfWork,
    R: TasteReader<U::Tx> + super::TasteAnswersReader<U::Tx>,
    B: EligibilityBarrier<U::Tx>,
    US: UserRepository<U::Tx>,
{
    pub async fn deck(
        &self,
        user: UserId,
        id: Uuid,
        after: i32,
        limit: i64,
    ) -> Result<super::CardsPage, TasteError> {
        if after < 0 || !(1..=50).contains(&limit) {
            return Err(TasteError::InvalidInput);
        }
        let page_limit = usize::try_from(limit).map_err(|_| TasteError::InvalidInput)?;
        let (mut tx, member) = self.read_period(user, id).await?;
        let mut cards = self
            .repo
            .deck(&mut tx, &member.profile.language, after, limit + 1)
            .await?;
        self.uow.commit(tx).await?;
        let next_after = (cards.len() > page_limit)
            .then(|| {
                cards.truncate(page_limit);
                cards.last().map(|card| card.position)
            })
            .flatten();
        Ok(super::CardsPage { cards, next_after })
    }

    pub async fn answers(
        &self,
        user: UserId,
        id: Uuid,
        after: Option<Uuid>,
        limit: i64,
    ) -> Result<super::AnswersPage, TasteError> {
        if !(1..=50).contains(&limit) {
            return Err(TasteError::InvalidInput);
        }
        let page_limit = usize::try_from(limit).map_err(|_| TasteError::InvalidInput)?;
        let (mut tx, _) = self.read_period(user, id).await?;
        let mut answers = self.repo.answers(&mut tx, id, after, limit + 1).await?;
        self.uow.commit(tx).await?;
        let next_after = (answers.len() > page_limit)
            .then(|| {
                answers.truncate(page_limit);
                answers.last().map(|answer| answer.card_id)
            })
            .flatten();
        Ok(super::AnswersPage {
            answers,
            next_after,
        })
    }
}

impl<U, R, B, US, I> TasteService<U, R, B, US, I>
where
    U: UnitOfWork,
    R: TasteReader<U::Tx> + super::TasteAnswersWriter<U::Tx>,
    B: EligibilityBarrier<U::Tx>,
    US: UserRepository<U::Tx>,
{
    async fn begin_answers(
        &self,
        user: UserId,
        id: Uuid,
    ) -> Result<(U::Tx, Membership), TasteError> {
        let mut tx = self.uow.begin().await?;
        if self
            .users
            .lock_active(&mut tx, user)
            .await
            .map_err(|_| StorageError)?
            .is_none()
        {
            return Err(TasteError::NotFound);
        }
        let member = self
            .repo
            .membership(&mut tx, user)
            .await?
            .filter(|m| m.id == id)
            .ok_or(TasteError::NotMember)?;
        Ok((tx, member))
    }

    pub async fn save_answers(
        &self,
        user: UserId,
        device: DeviceId,
        id: Uuid,
        items: &[super::Answer],
    ) -> Result<Vec<super::AnswerResult>, TasteError> {
        super::answers::validate(items)?;
        let (mut tx, member) = self.begin_answers(user, id).await?;
        if !self.repo.lock_device(&mut tx, user, device).await? {
            return Err(TasteError::InvalidDevice);
        }
        let mut sorted: Vec<_> = items.iter().enumerate().collect();
        sorted.sort_unstable_by_key(|(_, item)| item.card_id);
        let mut results = vec![super::AnswerStatus::Gone; items.len()];
        for (index, item) in sorted {
            results[index] = self
                .repo
                .save(&mut tx, id, device, &member.profile.language, item)
                .await?;
        }
        self.uow.commit(tx).await?;
        Ok(items
            .iter()
            .zip(results)
            .map(|(item, status)| super::AnswerResult {
                card_id: item.card_id,
                status,
            })
            .collect())
    }
}
