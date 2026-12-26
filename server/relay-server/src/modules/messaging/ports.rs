use super::{HistoryPage, InsertMessageError, NewMessage, StoredMessage};
use crate::modules::uow::StorageError;
use relay_domain::{ClientMessageId, ConversationId, SequenceNumber, UserId};
use std::future::Future;

/// Messaging-owned bounded parking for deletion cleanup.
pub trait CleanupMessages<Tx: Send>: Send + Sync {
    /// Park at most `batch` rows and return whether qualifying rows remain.
    fn park_batch(
        &self,
        tx: &mut Tx,
        author: UserId,
        chat: ConversationId,
        batch: usize,
    ) -> impl Future<Output = Result<bool, StorageError>> + Send;
}

pub trait MessageRepository<Tx: Send>: Send + Sync {
    fn find_by_idempotency_key(
        &self,
        tx: &mut Tx,
        sender: UserId,
        key: ClientMessageId,
    ) -> impl Future<Output = Result<Option<StoredMessage>, StorageError>> + Send;
    fn insert_message(
        &self,
        tx: &mut Tx,
        message: &NewMessage,
        sequence: SequenceNumber,
    ) -> impl Future<Output = Result<StoredMessage, InsertMessageError>> + Send;
    fn history(
        &self,
        tx: &mut Tx,
        conversation: ConversationId,
        before: Option<SequenceNumber>,
        limit: usize,
    ) -> impl Future<Output = Result<HistoryPage, StorageError>> + Send;
}

/// Check all references to a user's devices before deleting them.
pub trait RemovalMessages<Tx: Send>: Send + Sync {
    fn devices_referenced(
        &self,
        tx: &mut Tx,
        user: UserId,
    ) -> impl Future<Output = Result<bool, StorageError>> + Send;
}

/// Account-removal verification for this owner's data.
pub trait RemainingMessages<Tx: Send>: Send + Sync {
    fn remaining(
        &self,
        tx: &mut Tx,
        user: UserId,
    ) -> impl Future<Output = Result<bool, crate::modules::uow::StorageError>> + Send;
}
