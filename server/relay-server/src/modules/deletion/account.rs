//! Coordinates account tombstoning and durable cleanup through owner ports.
use std::sync::Arc;

use crate::modules::{
    auth::{
        AuthService, AuthServiceError, AuthenticatedCaller, DeletionPorts, SessionKicker,
        ports::{DeletionCodeRepository, DeletionSessionRepository},
    },
    devices::DeviceDeletionRepository,
    uow::UnitOfWork,
    users::{CleanupUsers, Password, UserDeletionRepository},
};

use super::{DeletionJobs, create_job_in};

type Tx<P> = <<P as crate::modules::auth::AuthPorts>::Uow as UnitOfWork>::Tx;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeletionOutcome {
    Deleted,
    InProgress,
}

pub struct AccountDeletionService<P: DeletionPorts, U, US, J, K> {
    pub auth: Arc<AuthService<P>>,
    pub uow: U,
    pub users: US,
    pub jobs: J,
    pub kicker: K,
    pub wake: Arc<tokio::sync::Notify>,
}

impl<P, U, US, J, K> AccountDeletionService<P, U, US, J, K>
where
    P: DeletionPorts,
    P::Users: UserDeletionRepository<Tx<P>>,
    P::Devices: DeviceDeletionRepository<Tx<P>>,
    P::Sessions: DeletionSessionRepository<Tx<P>>,
    P::EmailCodes: DeletionCodeRepository<Tx<P>>,
    U: UnitOfWork<Tx = Tx<P>>,
    US: CleanupUsers<Tx<P>>,
    J: DeletionJobs<Tx<P>>,
    K: SessionKicker,
{
    pub async fn delete_account(
        &self,
        caller: AuthenticatedCaller,
        password: Password,
    ) -> Result<DeletionOutcome, AuthServiceError> {
        let confirmed = self.auth.confirm_deletion(caller, password).await?;
        let mut tx = self
            .uow
            .begin()
            .await
            .map_err(|_| AuthServiceError::Internal)?;
        self.auth.delete_account_in(&mut tx, confirmed).await?;
        let now = self
            .jobs
            .now(&mut tx)
            .await
            .map_err(|_| AuthServiceError::Internal)?;
        create_job_in(&mut tx, caller.user_id, now, &self.users, &self.jobs)
            .await
            .map_err(|_| AuthServiceError::Internal)?;
        let committed = self.uow.commit(tx).await.is_ok();
        finish_commit(
            committed,
            &self.uow,
            &self.users,
            &self.kicker,
            &self.wake,
            caller.user_id,
        )
        .await
    }
}

async fn finish_commit<U, US, K>(
    committed: bool,
    uow: &U,
    users: &US,
    kicker: &K,
    wake: &tokio::sync::Notify,
    user: relay_domain::UserId,
) -> Result<DeletionOutcome, AuthServiceError>
where
    U: UnitOfWork,
    US: CleanupUsers<U::Tx>,
    K: SessionKicker,
{
    let outcome = if committed {
        DeletionOutcome::Deleted
    } else {
        match uow.begin().await {
            Ok(mut tx) => match users.lock_deleted(&mut tx, user).await {
                Ok(Some(true)) => DeletionOutcome::Deleted,
                Ok(_) => return Err(AuthServiceError::Internal),
                Err(_) => DeletionOutcome::InProgress,
            },
            Err(_) => DeletionOutcome::InProgress,
        }
    };
    // A process dying after commit has no sockets to kick; startup finds the job.
    kicker.kick_user(user);
    wake.notify_one();
    Ok(outcome)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::modules::uow::StorageError;
    use relay_domain::{DeviceId, SessionId, UserId};
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct Uow(bool);
    impl UnitOfWork for Uow {
        type Tx = ();
        async fn begin(&self) -> Result<(), StorageError> {
            if self.0 { Err(StorageError) } else { Ok(()) }
        }
        async fn commit(&self, _: ()) -> Result<(), StorageError> {
            Err(StorageError)
        }
    }
    struct Users(Result<Option<bool>, StorageError>);
    impl CleanupUsers<()> for Users {
        async fn lock_deleted(&self, _: &mut (), _: UserId) -> Result<Option<bool>, StorageError> {
            self.0
        }
    }
    #[derive(Default)]
    struct Kicks(AtomicUsize);
    impl SessionKicker for Kicks {
        fn kick_session(&self, _: SessionId) {}
        fn kick_family(&self, _: crate::modules::auth::SessionFamily) {}
        fn kick_device(&self, _: DeviceId) {}
        fn kick_user(&self, _: UserId) {
            self.0.fetch_add(1, Ordering::SeqCst);
        }
    }
    #[tokio::test]
    async fn commit_error_reconciles_and_kicks_when_outcome_is_uncertain_or_deleted() {
        let user = UserId(uuid::Uuid::nil());
        for (row, expected, kicks) in [
            (Ok(Some(true)), Ok(DeletionOutcome::Deleted), 1),
            (Ok(Some(false)), Err(AuthServiceError::Internal), 0),
            (Err(StorageError), Ok(DeletionOutcome::InProgress), 1),
        ] {
            let kicker = Kicks::default();
            assert_eq!(
                finish_commit(
                    false,
                    &Uow(false),
                    &Users(row),
                    &kicker,
                    &tokio::sync::Notify::new(),
                    user
                )
                .await,
                expected
            );
            assert_eq!(kicker.0.load(Ordering::SeqCst), kicks);
        }
        let kicker = Kicks::default();
        assert_eq!(
            finish_commit(
                false,
                &Uow(true),
                &Users(Ok(None)),
                &kicker,
                &tokio::sync::Notify::new(),
                user
            )
            .await,
            Ok(DeletionOutcome::InProgress)
        );
        assert_eq!(kicker.0.load(Ordering::SeqCst), 1);
    }
}
