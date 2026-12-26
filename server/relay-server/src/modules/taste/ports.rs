use super::{Membership, MembershipOverview, Profile};
use crate::modules::uow::StorageError;
use relay_domain::UserId;
use sqlx::types::Uuid;
use std::future::Future;

pub trait TasteReader<Tx: Send>: Send + Sync {
    fn refused(
        &self,
        tx: &mut Tx,
        user: UserId,
    ) -> impl Future<Output = Result<bool, StorageError>> + Send;
    fn membership(
        &self,
        tx: &mut Tx,
        user: UserId,
    ) -> impl Future<Output = Result<Option<Membership>, StorageError>> + Send;
    fn newest(
        &self,
        tx: &mut Tx,
        user: UserId,
    ) -> impl Future<Output = Result<Option<Uuid>, StorageError>> + Send;
    fn overview(
        &self,
        tx: &mut Tx,
        user: UserId,
    ) -> impl Future<Output = Result<Option<MembershipOverview>, StorageError>> + Send;
}

pub trait TasteWriter<Tx: Send>: Send + Sync {
    fn answer(
        &self,
        tx: &mut Tx,
        user: UserId,
        refused: bool,
    ) -> impl Future<Output = Result<(), StorageError>> + Send;
    fn insert(
        &self,
        tx: &mut Tx,
        user: UserId,
        id: Uuid,
        profile: &Profile,
        introductions: bool,
    ) -> impl Future<Output = Result<Membership, StorageError>> + Send;
    fn update(
        &self,
        tx: &mut Tx,
        user: UserId,
        membership: &Membership,
    ) -> impl Future<Output = Result<(), StorageError>> + Send;
    fn leave(
        &self,
        tx: &mut Tx,
        user: UserId,
        id: Uuid,
    ) -> impl Future<Output = Result<bool, StorageError>> + Send;
}
