//! Receipts module ports and cross-module unit-of-work bundle (ARC-019, ARC-024, BE-039).

use std::future::Future;

use relay_domain::{EventSeq, UserId};

use crate::{
    infrastructure::outbox::OutboxWriter,
    modules::{
        conversations::{
            AdvancingMember, ConversationDeliveryRepository, ConversationReadRepository,
            ConversationRepository,
        },
        devices::{DeviceAckRepository, DeviceAuthorizationReader},
        sync::{SyncReceiptRepository, SyncRepository},
        uow::{StorageError, UnitOfWork},
    },
};

use super::model::{DeliveryCandidateSnapshot, DeliveryRecomputeSnapshot};

/// Read-only single-snapshot discovery and recomputation queries for `ReceiptsService::ack_cursor`.
pub trait DeliverySnapshotRepository<Tx: Send>: Send + Sync {
    /// Reads `(head, pruned_before_seq)` and candidate conversations in ONE SQL snapshot.
    /// Uses recovery discovery across all chats with undelivered messages when `prev_max < pruned_before_seq`.
    fn discover_candidates(
        &self,
        tx: &mut Tx,
        user_id: UserId,
        prev_max: EventSeq,
        cursor: EventSeq,
    ) -> impl Future<Output = Result<DeliveryCandidateSnapshot, StorageError>> + Send;

    /// Recomputes `covered_seq`, max peer message in `(old_delivered, covered_seq]`, and
    /// `(head, pruned_before_seq)` in ONE SQL snapshot (also runs when `locked` is empty).
    fn recompute_and_check_pruning(
        &self,
        tx: &mut Tx,
        user_id: UserId,
        cursor: EventSeq,
        locked: &[AdvancingMember],
    ) -> impl Future<Output = Result<DeliveryRecomputeSnapshot, StorageError>> + Send;
}

pub(super) type Tx<P> = <<P as ReceiptsPorts>::Uow as UnitOfWork>::Tx;

/// Dependency bundle for [`super::ReceiptsService`] (ARC-022, ARC-024).
pub trait ReceiptsPorts: Send + Sync {
    type Uow: UnitOfWork;
    type Devices: DeviceAckRepository<Tx<Self>> + DeviceAuthorizationReader<Tx<Self>>;
    type Conversations: ConversationRepository<Tx<Self>>
        + ConversationDeliveryRepository<Tx<Self>>
        + ConversationReadRepository<Tx<Self>>;
    type Sync: SyncRepository<Tx<Self>> + SyncReceiptRepository<Tx<Self>>;
    type Snapshots: DeliverySnapshotRepository<Tx<Self>>;
    type Outbox: OutboxWriter<Tx<Self>>;

    fn uow(&self) -> &Self::Uow;
    fn devices(&self) -> &Self::Devices;
    fn conversations(&self) -> &Self::Conversations;
    fn sync(&self) -> &Self::Sync;
    fn snapshots(&self) -> &Self::Snapshots;
    fn outbox(&self) -> &Self::Outbox;
}
