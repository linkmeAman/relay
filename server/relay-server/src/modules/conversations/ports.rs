use super::{Conversation, ConversationSummary, CreateDirectError, DirectKey};
use crate::modules::uow::StorageError;
use relay_domain::{ConversationId, EventSeq, SequenceNumber, UserId};
use std::future::Future;

/// Conversation-owned reads and locks for one-chat deletion cleanup (ADR-062).
pub trait CleanupConversations<Tx: Send>: Send + Sync {
    /// Discover the members of a direct chat before taking its pair lock.
    fn cleanup_members(
        &self,
        tx: &mut Tx,
        chat: ConversationId,
    ) -> impl Future<Output = Result<Vec<UserId>, StorageError>> + Send;
    /// Lock the chat counter and then member rows, returning the message head.
    fn lock_cleanup_chat(
        &self,
        tx: &mut Tx,
        chat: ConversationId,
    ) -> impl Future<Output = Result<Option<SequenceNumber>, StorageError>> + Send;
    /// Find at most `limit` unfinished chats after the cursor, in ID order.
    fn next_cleanup_chats(
        &self,
        tx: &mut Tx,
        author: UserId,
        after: Option<ConversationId>,
        limit: usize,
    ) -> impl Future<Output = Result<Vec<ConversationId>, StorageError>> + Send;
}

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
    fn summary(
        &self,
        caller: UserId,
        id: ConversationId,
    ) -> impl Future<Output = Result<ConversationSummary, super::ConversationsError>> + Send;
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

    /// Checks the creator's stops after locking their member row.
    fn has_receipt_stop(
        &self,
        tx: &mut Tx,
        conversation_id: ConversationId,
        user_id: UserId,
    ) -> impl Future<Output = Result<bool, StorageError>> + Send;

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

/// Why a creator stopped contact with another user (`ADR-063`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ContactStopReason {
    Block,
    Ended,
}

impl ContactStopReason {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Block => "block",
            Self::Ended => "ended",
        }
    }
}

/// One stop created by `from_user` against `to_user`; either direction stops contact (`ADR-063`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ContactStop {
    pub from_user: UserId,
    pub to_user: UserId,
    pub reason: ContactStopReason,
    pub frozen_delivered_sequence: Option<SequenceNumber>,
    pub frozen_read_sequence: Option<SequenceNumber>,
}

/// One member's true receipt positions, read from the locked member row (`ADR-063`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReceiptPositions {
    pub delivered: SequenceNumber,
    pub read: SequenceNumber,
}

/// Conversations-owned pair locking and contact-stop storage (`ADR-063`, `ARC-022`, `BE-035`).
pub trait ContactStopRepository<Tx: Send>: Send + Sync {
    /// Transaction-scoped pair lock from sorted IDs in a dedicated advisory namespace.
    fn lock_pair(
        &self,
        tx: &mut Tx,
        a: UserId,
        b: UserId,
    ) -> impl Future<Output = Result<(), StorageError>> + Send;

    /// Locks the chat counter without changing it, as a send does. The caller holds
    /// `lock_pair` and both user rows.
    fn lock_chat_counter(
        &self,
        tx: &mut Tx,
        conversation_id: ConversationId,
    ) -> impl Future<Output = Result<(), StorageError>> + Send;

    /// Locks `creator`'s member row, where stops and receipts meet, and returns both positions
    /// from that one row version. The caller already holds the chat counter.
    fn lock_receipt_positions(
        &self,
        tx: &mut Tx,
        conversation_id: ConversationId,
        creator: UserId,
    ) -> impl Future<Output = Result<ReceiptPositions, StorageError>> + Send;

    /// Every stop between `a` and `b` in either direction. Decisions require the pair
    /// lock for sends, stops, new chats and matches. For `sync.ack` and
    /// `conversation.read`, lock the receipt creator's member row and read stops in a
    /// later statement; only that creator's stops govern the receipt. Receipts never take
    /// the pair lock. Without either lock, this is only suitable for display.
    fn stops_between(
        &self,
        tx: &mut Tx,
        a: UserId,
        b: UserId,
    ) -> impl Future<Output = Result<Vec<ContactStop>, StorageError>> + Send;

    /// Inserts one stop, copying an earlier stop's frozen positions by the same creator.
    /// The caller holds `lock_pair` and reads the passed frozen positions under the chat
    /// counter and creator's member row locks, after the user rows (`ADR-063`). Both
    /// positions are `None` when the users have no chat.
    fn insert_stop(
        &self,
        tx: &mut Tx,
        stop: ContactStop,
    ) -> impl Future<Output = Result<bool, StorageError>> + Send;

    /// Removes this exact stop, returning whether a row was removed. The caller must
    /// hold `lock_pair` for these users in the same transaction because insertions
    /// copy frozen positions from an earlier stop. It also holds the user rows, the chat
    /// counter and the creator's member row, taken in that order (`ADR-063`): removing a
    /// stop takes the same locks as creating one.
    fn remove_stop(
        &self,
        tx: &mut Tx,
        from_user: UserId,
        to_user: UserId,
        reason: ContactStopReason,
    ) -> impl Future<Output = Result<bool, StorageError>> + Send;
}

/// Bounded read role for listing people a caller has blocked (`ADR-063`, `SOL-019`).
pub trait BlockedPeopleReader<Tx: Send>: Send + Sync {
    /// One keyset page of `from_user`'s `block` stops (excluding deleted people),
    /// ordered newest `created_at` first then `to_user` ascending, without locking (`ADR-063`).
    fn blocked_people_page(
        &self,
        tx: &mut Tx,
        from_user: UserId,
        limit: usize,
        cursor: Option<super::BlockedPersonCursor>,
    ) -> impl Future<Output = Result<Vec<super::BlockedPerson>, StorageError>> + Send;
}

/// Account-removal verification for this owner's data.
pub trait RemainingNotices<Tx: Send>: Send + Sync {
    fn remaining(
        &self,
        tx: &mut Tx,
        user: UserId,
    ) -> impl Future<Output = Result<bool, crate::modules::uow::StorageError>> + Send;
}

/// Conversations-owned removal and verification of contact stops during account deletion (`ADR-062`, `ADR-063`, `ARC-022`).
pub trait ContactStopRemoval<Tx: Send>: Send + Sync {
    /// Deletes every stop made by or against `user` inside the caller's open transaction,
    /// returning the number of rows removed.
    ///
    /// Emits no `contact.changed` events: the account is gone (tombstoned, credentials/sessions
    /// removed) and peers only observe that stops involving the deleted user no longer apply.
    ///
    /// Caller lock contract (`ADR-062`, `ADR-063`): the caller MUST already hold inside `tx`
    /// 1. the shared eligibility barrier (`EligibilityBarrier::lock_shared`), and
    /// 2. `users(user)` `FOR NO KEY UPDATE` (acquired before any `contact_stops` write).
    ///
    /// Do NOT take a pair lock and do NOT lock the other person's `users` row; rows are
    /// locked and deleted in `(from_user, to_user, reason)` primary key order so concurrent
    /// deletions cannot cycle.
    fn remove_stops_of(
        &self,
        tx: &mut Tx,
        user: UserId,
    ) -> impl Future<Output = Result<u64, StorageError>> + Send;

    /// Counts remaining `contact_stops` rows made by or against `user` inside the caller's
    /// closing deletion transaction (`ADR-062`).
    fn stops_left(
        &self,
        tx: &mut Tx,
        user: UserId,
    ) -> impl Future<Output = Result<i64, StorageError>> + Send;
}
