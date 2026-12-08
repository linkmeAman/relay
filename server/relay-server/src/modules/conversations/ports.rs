use super::{Conversation, ConversationSummary, CreateDirectError, DirectKey};
use crate::modules::uow::StorageError;
use relay_domain::{ConversationId, SequenceNumber, UserId};
use std::future::Future;

pub trait ConversationRepository<Tx: Send>: Send + Sync {
    fn next_sequence(
        &self,
        tx: &mut Tx,
        conversation: ConversationId,
    ) -> impl Future<Output = Result<SequenceNumber, StorageError>> + Send;
    fn find_direct(
        &self,
        tx: &mut Tx,
        key: &DirectKey,
    ) -> impl Future<Output = Result<Option<Conversation>, StorageError>> + Send;
    fn create_direct(
        &self,
        tx: &mut Tx,
        id: ConversationId,
        key: &DirectKey,
        a: UserId,
        b: UserId,
    ) -> impl Future<Output = Result<Conversation, CreateDirectError>> + Send;
    fn members(
        &self,
        tx: &mut Tx,
        id: ConversationId,
    ) -> impl Future<Output = Result<Vec<UserId>, StorageError>> + Send;
    fn is_member(
        &self,
        tx: &mut Tx,
        id: ConversationId,
        user: UserId,
    ) -> impl Future<Output = Result<bool, StorageError>> + Send;
    fn list_for_user(
        &self,
        tx: &mut Tx,
        user: UserId,
        limit: i64,
    ) -> impl Future<Output = Result<Vec<ConversationSummary>, StorageError>> + Send;
}
