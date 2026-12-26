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
