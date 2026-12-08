use super::{HistoryPage, InsertMessageError, NewMessage, StoredMessage};
use crate::modules::uow::StorageError;
use relay_domain::{ClientMessageId, ConversationId, SequenceNumber, UserId};
use std::future::Future;

pub trait MessageRepository<Tx: Send>: Send + Sync {
    fn find_by_idempotency_key(
        &self,
        tx: &mut Tx,
        sender: UserId,
        key: ClientMessageId,
    ) -> impl Future<Output = Result<Option<StoredMessage>, StorageError>> + Send;
    fn next_sequence(
        &self,
        tx: &mut Tx,
        conversation: ConversationId,
    ) -> impl Future<Output = Result<SequenceNumber, StorageError>> + Send;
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
