use super::{Conversation, ConversationSummary, CreateDirectError, DirectKey};
use crate::modules::uow::StorageError;
use relay_domain::{ConversationId, EventSeq, SequenceNumber, UserId};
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

/// Bounded activity-ordered conversation reads for the HTTP application service.
pub trait ConversationListing<Tx: Send>: Send + Sync {
    fn page_for_user(
        &self,
        tx: &mut Tx,
        user: UserId,
        limit: usize,
        cursor: Option<super::ConversationCursor>,
    ) -> impl Future<Output = Result<Vec<ConversationSummary>, StorageError>> + Send;
    fn summary(
        &self,
        tx: &mut Tx,
        id: ConversationId,
        user: UserId,
    ) -> impl Future<Output = Result<Option<ConversationSummary>, StorageError>> + Send;
}

/// Conversation use cases consumed by HTTP; persistence models stay behind the facade.
pub trait ConversationApi: Send + Sync + 'static {
    fn open_direct_by_handle(
        &self,
        caller: UserId,
        handle: crate::modules::users::Handle,
    ) -> impl Future<Output = Result<(ConversationSummary, bool), super::ConversationsError>> + Send;
    fn page(
        &self,
        caller: UserId,
        limit: usize,
        cursor: Option<super::ConversationCursor>,
    ) -> impl Future<Output = Result<super::ConversationPage, super::ConversationsError>> + Send;
    fn history(
        &self,
        caller: UserId,
        id: ConversationId,
        before: Option<SequenceNumber>,
        limit: usize,
    ) -> impl Future<
        Output = Result<crate::modules::messaging::HistoryPage, super::ConversationsError>,
    > + Send;
}

/// Locked member row whose `last_delivered_sequence` can advance for `sync.ack` (`ADR-053`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AdvancingMember {
    pub conversation_id: ConversationId,
    pub last_delivered_sequence: SequenceNumber,
}

/// Conversations-owned port for locking and advancing `conversation_members.last_delivered_sequence` (`ARC-022`, `ARC-023`, `ARC-024`).
pub trait ConversationDeliveryRepository<Tx: Send>: Send + Sync {
    /// Locks only candidate member rows of `user_id` whose covered sequence advances,
    /// ordered strictly by `conversation_id ASC FOR UPDATE OF cm`.
    fn lock_advancing_members(
        &self,
        tx: &mut Tx,
        user_id: UserId,
        conversation_ids: &[ConversationId],
        cursor: EventSeq,
    ) -> impl Future<Output = Result<Vec<AdvancingMember>, StorageError>> + Send;

    /// Monotonically advances `last_delivered_sequence` for already-locked `(conversation_id, user_id)` rows.
    fn advance_delivered_sequences(
        &self,
        tx: &mut Tx,
        user_id: UserId,
        updates: &[(ConversationId, SequenceNumber)],
    ) -> impl Future<Output = Result<(), StorageError>> + Send;
}

/// Conversations-owned port for moving `conversation_members.last_read_sequence` (`BE-024`, `ARC-023`, `ARC-024`).
pub trait ConversationReadRepository<Tx: Send>: Send + Sync {
    /// Locks the member row `FOR UPDATE` and returns its `last_read_sequence`, or `None` when
    /// `user_id` is not a member or the conversation does not exist.
    fn lock_read_cursor(
        &self,
        tx: &mut Tx,
        conversation_id: ConversationId,
        user_id: UserId,
    ) -> impl Future<Output = Result<Option<SequenceNumber>, StorageError>> + Send;

    /// Reads the committed `last_sequence` of a conversation without a row lock, so a paused
    /// `send` never blocks it (`BE-006`).
    fn committed_head(
        &self,
        tx: &mut Tx,
        conversation_id: ConversationId,
    ) -> impl Future<Output = Result<SequenceNumber, StorageError>> + Send;

    /// Monotonically advances `last_read_sequence` for an already-locked member row.
    fn advance_read_cursor(
        &self,
        tx: &mut Tx,
        conversation_id: ConversationId,
        user_id: UserId,
        sequence: SequenceNumber,
    ) -> impl Future<Output = Result<(), StorageError>> + Send;
}
