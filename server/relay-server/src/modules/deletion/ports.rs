//! Push attempts have no owning module yet; this port belongs here until one exists.
use crate::modules::uow::StorageError;
use relay_domain::UserId;
use std::future::Future;
use time::OffsetDateTime;

pub trait RemovalPushAttempts<Tx: Send>: Send + Sync {
    fn remove_settled(
        &self,
        tx: &mut Tx,
        user: UserId,
        now: OffsetDateTime,
    ) -> impl Future<Output = Result<bool, StorageError>> + Send;
}

pub trait RemainingPushAttempts<Tx: Send>: Send + Sync {
    fn remaining(
        &self,
        tx: &mut Tx,
        user: UserId,
    ) -> impl Future<Output = Result<bool, StorageError>> + Send;
}

/// Matching-owned data removed under the shared eligibility barrier and user lock.
pub trait RemovalMatching<Tx: Send>: Send + Sync {
    fn remove_all(
        &self,
        tx: &mut Tx,
        user: UserId,
    ) -> impl Future<Output = Result<(), StorageError>> + Send;
    fn left(
        &self,
        tx: &mut Tx,
        user: UserId,
    ) -> impl Future<Output = Result<bool, StorageError>> + Send;
}

/// Durable job storage. Each claim owns exactly one batch.
pub trait DeletionJobs<Tx: Send>: Send + Sync {
    fn any(&self) -> impl Future<Output = Result<bool, StorageError>> + Send;
    fn create(
        &self,
        tx: &mut Tx,
        user: UserId,
        now: OffsetDateTime,
    ) -> impl Future<Output = Result<(), StorageError>> + Send;
    fn claim(
        &self,
    ) -> impl Future<Output = Result<Option<(UserId, i64, i32)>, StorageError>> + Send;
    fn release(
        &self,
        user: UserId,
        token: i64,
        wait: bool,
    ) -> impl Future<Output = Result<bool, StorageError>> + Send;
    fn fail(
        &self,
        user: UserId,
        token: i64,
        delay_minutes: i32,
    ) -> impl Future<Output = Result<bool, StorageError>> + Send;
    fn finish(
        &self,
        tx: &mut Tx,
        user: UserId,
        token: i64,
    ) -> impl Future<Output = Result<bool, StorageError>> + Send;
    fn counts(&self) -> impl Future<Output = Result<(u64, u64), StorageError>> + Send;
    fn now(&self, tx: &mut Tx)
    -> impl Future<Output = Result<OffsetDateTime, StorageError>> + Send;
}
