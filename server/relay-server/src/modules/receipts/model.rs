//! Receipts module value types and snapshot projections (ADR-053, BE-023).

use relay_domain::{ConversationId, EventSeq, MessageId, SequenceNumber, UserId};

/// Summary of an idempotent `ReceiptsService::ack_cursor` transaction.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AckOutcome {
    pub cursor: EventSeq,
    pub prev_max: EventSeq,
    pub advanced_conversations: usize,
    pub receipts_emitted: usize,
}

/// Result of an idempotent `ReceiptsService::mark_read` transaction (`BE-024`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReadOutcome {
    /// Stored read position after the call; never lower than before it.
    pub last_read_sequence: SequenceNumber,
    /// `false` when the request was equal to or below the stored position and nothing was written.
    pub advanced: bool,
}

/// One-snapshot candidate discovery output (`user_event_counters` + candidate conversations).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeliveryCandidateSnapshot {
    pub head: EventSeq,
    pub pruned_before_seq: EventSeq,
    pub conversation_ids: Vec<ConversationId>,
}

/// Highest peer message covered by a delivery advance within one conversation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PeerMessageRef {
    pub message_id: MessageId,
    pub sender_id: UserId,
    pub sequence_number: SequenceNumber,
}

/// Recomputed delivery advance and optional peer receipt target for one locked conversation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DeliveryReceiptTarget {
    pub conversation_id: ConversationId,
    pub covered_seq: SequenceNumber,
    pub peer_message: Option<PeerMessageRef>,
}

/// One-snapshot recompute and pruning-floor check output after member locks are held.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeliveryRecomputeSnapshot {
    pub head: EventSeq,
    pub pruned_before_seq: EventSeq,
    pub targets: Vec<DeliveryReceiptTarget>,
}
