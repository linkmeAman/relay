//! Receipts module application service (ARC-019, BE-006, BE-023, PRO-040, ADR-053).

use std::collections::BTreeMap;

use relay_domain::{ConversationId, DeviceId, EventSeq, SequenceNumber, UserId};

use crate::{
    infrastructure::outbox::{OutboxRow, OutboxWriter, Topic, WakePayload},
    modules::{
        conversations::ConversationDeliveryRepository,
        devices::DeviceAckRepository,
        sync::{EventType, NewUserEvent, RESET_THRESHOLD, SyncReceiptRepository, SyncRepository},
        uow::{StorageError, UnitOfWork},
    },
};

use super::{
    error::ReceiptsError,
    model::{AckOutcome, PeerMessageRef},
    ports::{DeliverySnapshotRepository, ReceiptsPorts},
};

/// Application service turning device `sync.ack` cursors into cumulative `message.delivered` receipts.
///
/// # Global Lock Order (`BE-006`, `ADR-053`)
///
/// | Tx | Locks Held (in acquisition order) | Locks Awaited / Contention Target |
/// |---|---|---|
/// | `register(U)` | `users(U)` (`INSERT`) -> `users(U) FOR NO KEY UPDATE` -> `email_codes` | `users(U)` (auth ops) |
/// | `resend` / `reset_req(U)` | `users(U) FOR NO KEY UPDATE` -> `email_codes` | `users(U)` (auth ops) |
/// | `verify_email(U)` | `users(U) FOR NO KEY UPDATE` -> `email_codes FOR UPDATE` -> `users(U) UPDATE` (`NO KEY`) -> `devices(U) FOR UPDATE` (`id ASC`) -> `sessions` | `users(U)` (auth), `devices(U)` (`refresh`/`revoke`/`ack`), `sessions` (`refresh`) |
/// | `login(U)` | `users(U) FOR NO KEY UPDATE` -> `devices(U)` (`INSERT`, `UPDATE`) -> `sessions` (`INSERT`) | `users(U)` (auth ops) |
/// | `confirm_password_reset(U)` | `users(U) FOR NO KEY UPDATE` -> `email_codes FOR UPDATE` -> `users(U) UPDATE` (`NO KEY`) -> `devices(U) FOR UPDATE` (`id ASC`) -> `sessions` | `users(U)` (auth), `devices(U)` (`refresh`/`revoke`/`ack`), `sessions` (`refresh`) |
/// | `refresh(D)` | `devices(D) FOR UPDATE OF d` -> `sessions` (`UPDATE`, `INSERT`) -> `devices(D) UPDATE` | `devices(D)` (`reset`/`verify`/`revoke`/`ack`), `sessions` (`reset`/`verify`/`revoke`) |
/// | `revoke_device(D)` | `devices(D) UPDATE` -> `sessions` | `devices(D)` (`reset`/`verify`/`refresh`/`ack`), `sessions` (`reset`/`verify`/`refresh`) |
/// | `open_direct(A, B)` | `conversations` -> `conversation_counters` + `conversation_members` -> `user_event_counters(user_id ASC)` -> `user_events` (`KEY SHARE` `users`) -> `outbox_events` | `user_event_counters` (`send`/`ack`/`read`) |
/// | `send(conv)` | `conversation_counters(conv)` -> `messages` (`KEY SHARE` `conv,U,D`) -> `user_event_counters(user_id ASC)` -> `user_events` (`KEY SHARE` `users`) -> `outbox_events` | `conversation_counters` (`send`), `user_event_counters` (`send`/`ack`/`read`) |
/// | `ack(R)` | `devices(R) FOR NO KEY UPDATE` (`id ASC`) -> `conversation_members(conv ASC, R) FOR UPDATE` -> `user_event_counters(sender_id ASC)` -> `user_events` (`KEY SHARE` `users(S)`) -> `outbox_events` | `devices(R)` (`reset`/`verify`/`refresh`/`revoke`/`ack(R)`), `conversation_members(conv, R)` (`read(R)`), `user_event_counters(S)` (`send`/`ack`/`read`) |
/// | `read(conv, U)` (PR2c) | `conversation_members(conv, U) FOR UPDATE` -> plain `SELECT cc` -> `user_event_counters(user_id ASC)` -> `user_events` (`KEY SHARE` `users(U)`) -> `outbox_events` | `conversation_members(conv, U)` (`ack(U)`/`read(U)`), `user_event_counters` (`send`/`ack`/`read`) |
///
/// `users.rs` uses `FOR NO KEY UPDATE` instead of `FOR UPDATE`: auth stays serialized with itself
/// while `FOR KEY SHARE` from `messages` / `user_events` / `user_event_counters` never blocks on
/// auth, eliminating the 3-way `ack` / `send` (or `read`) / `reset` cycle. `ack(R)` never touches
/// `users(R)` and drops the FK on `user_events.actor_id` (`ADR-053`).
pub struct ReceiptsService<P: ReceiptsPorts> {
    ports: P,
}

impl<P: ReceiptsPorts> ReceiptsService<P> {
    pub fn new(ports: P) -> Self {
        Self { ports }
    }

    /// Processes a device's `sync.ack(cursor)` atomically in one transaction (`BE-023`, `PRO-040`).
    pub async fn ack_cursor(
        &self,
        caller: UserId,
        caller_device: DeviceId,
        cursor: EventSeq,
    ) -> Result<AckOutcome, ReceiptsError> {
        let mut tx = self.ports.uow().begin().await?;

        // 1. Plain read of head and pruned floor without locks.
        let bounds = self
            .ports
            .sync()
            .cursor_bounds(&mut tx, caller)
            .await
            .map_err(|_| StorageError)?;
        let retained_floor = EventSeq(
            bounds
                .pruned_before_seq
                .0
                .max(bounds.head.0.saturating_sub(RESET_THRESHOLD)),
        );
        if cursor > bounds.head {
            return Err(ReceiptsError::InvalidCursor);
        }
        if cursor < retained_floor {
            return Err(ReceiptsError::ResetRequired { head: bounds.head });
        }

        // 2. Lock all devices of `caller` (active + revoked) ordered by id FOR NO KEY UPDATE.
        let devices = self
            .ports
            .devices()
            .lock_for_ack(&mut tx, caller)
            .await
            .map_err(|_| StorageError)?;
        let Some(caller_dev) = devices.iter().find(|d| d.id == caller_device) else {
            return Err(ReceiptsError::DeviceInactive);
        };
        if caller_dev.revoked_at.is_some() {
            return Err(ReceiptsError::DeviceInactive);
        }
        let prev_max = devices
            .iter()
            .map(|d| d.acked_event_seq)
            .max()
            .unwrap_or(EventSeq(0));
        if cursor > caller_dev.acked_event_seq {
            self.ports
                .devices()
                .advance_acked_cursor(&mut tx, caller, caller_device, cursor)
                .await
                .map_err(|_| StorageError)?;
        }
        if cursor <= prev_max {
            self.ports.uow().commit(tx).await?;
            return Ok(AckOutcome {
                cursor,
                prev_max,
                advanced_conversations: 0,
                receipts_emitted: 0,
            });
        }

        // 3. One-snapshot candidate discovery + pruned floor check (recovery search if prev_max < floor).
        let candidates = self
            .ports
            .snapshots()
            .discover_candidates(&mut tx, caller, prev_max, cursor)
            .await?;
        if candidates.pruned_before_seq > cursor {
            return Err(ReceiptsError::ResetRequired {
                head: candidates.head,
            });
        }

        // 4. Lock only advancing member rows ordered by conversation_id ASC, recompute, and run
        // the final pruning check even when there are zero candidates.
        let locked_members = if candidates.conversation_ids.is_empty() {
            Vec::new()
        } else {
            self.ports
                .conversations()
                .lock_advancing_members(&mut tx, caller, &candidates.conversation_ids, cursor)
                .await?
        };
        let recomputed = self
            .ports
            .snapshots()
            .recompute_and_check_pruning(&mut tx, caller, cursor, &locked_members)
            .await?;
        if recomputed.pruned_before_seq > cursor {
            return Err(ReceiptsError::ResetRequired {
                head: recomputed.head,
            });
        }

        if recomputed.targets.is_empty() {
            self.ports.uow().commit(tx).await?;
            return Ok(AckOutcome {
                cursor,
                prev_max,
                advanced_conversations: 0,
                receipts_emitted: 0,
            });
        }

        let updates: Vec<(ConversationId, SequenceNumber)> = recomputed
            .targets
            .iter()
            .map(|t| (t.conversation_id, t.covered_seq))
            .collect();
        let advanced_conversations = updates.len();
        self.ports
            .conversations()
            .advance_delivered_sequences(&mut tx, caller, &updates)
            .await?;

        // Lock each distinct affected sender's event counter once in ascending user_id order.
        type SenderReceipts = (UserId, Vec<(ConversationId, PeerMessageRef)>);
        let mut by_sender: BTreeMap<[u8; 16], SenderReceipts> = BTreeMap::new();
        for target in recomputed.targets {
            if let Some(msg) = target.peer_message {
                by_sender
                    .entry(*msg.sender_id.0.as_bytes())
                    .or_insert_with(|| (msg.sender_id, Vec::new()))
                    .1
                    .push((target.conversation_id, msg));
            }
        }

        let mut outbox_rows = Vec::with_capacity(by_sender.len());
        let mut receipts_emitted = 0usize;
        for (_, (sender_id, receipts)) in by_sender {
            let count = u64::try_from(receipts.len()).map_err(|_| StorageError)?;
            let end_seq = self
                .ports
                .sync()
                .reserve_event_seqs(&mut tx, sender_id, count)
                .await
                .map_err(|_| StorageError)?;
            let start_seq = end_seq
                .0
                .checked_sub(count)
                .and_then(|base| base.checked_add(1))
                .ok_or(StorageError)?;
            for (seq, (conversation_id, msg)) in (start_seq..).zip(receipts) {
                self.ports
                    .sync()
                    .insert_event(
                        &mut tx,
                        sender_id,
                        EventSeq(seq),
                        &NewUserEvent {
                            event_type: EventType::MessageDelivered,
                            conversation_id: Some(conversation_id),
                            message_id: Some(msg.message_id),
                            sequence_number: Some(msg.sequence_number),
                            actor_id: Some(caller),
                        },
                    )
                    .await
                    .map_err(|_| StorageError)?;
                receipts_emitted += 1;
            }
            outbox_rows.push(OutboxRow {
                topic: Topic::Wake,
                user_id: sender_id,
                payload: WakePayload {
                    event_head: end_seq,
                },
            });
        }
        if !outbox_rows.is_empty() {
            self.ports
                .outbox()
                .insert_rows(&mut tx, &outbox_rows)
                .await
                .map_err(|_| StorageError)?;
        }

        self.ports.uow().commit(tx).await?;
        Ok(AckOutcome {
            cursor,
            prev_max,
            advanced_conversations,
            receipts_emitted,
        })
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::{
        infrastructure::outbox::OutboxError,
        modules::{
            conversations::AdvancingMember,
            devices::{DeviceAckState, DevicesError},
            receipts::model::{
                DeliveryCandidateSnapshot, DeliveryReceiptTarget, DeliveryRecomputeSnapshot,
            },
            sync::{CursorBounds, SyncError, UserEvent},
        },
    };
    use relay_domain::MessageId;
    use std::sync::{Arc, Mutex};
    use time::OffsetDateTime;
    use uuid::Uuid;

    #[derive(Clone, Default)]
    struct State {
        head: u64,
        pruned: u64,
        devices: Vec<DeviceAckState>,
        candidates: Vec<ConversationId>,
        targets: Vec<DeliveryReceiptTarget>,
        recompute_pruned_override: Option<u64>,
        recompute_calls: usize,
        reserved_order: Vec<(UserId, u64)>,
        events: Vec<(UserId, EventSeq, NewUserEvent)>,
        outbox: Vec<OutboxRow>,
        delivered: BTreeMap<Uuid, SequenceNumber>,
        commits: usize,
    }

    #[derive(Clone, Default)]
    struct Fake(Arc<Mutex<State>>);

    struct Tx(State);

    impl UnitOfWork for Fake {
        type Tx = Tx;
        async fn begin(&self) -> Result<Tx, StorageError> {
            Ok(Tx(self.0.lock().unwrap().clone()))
        }
        async fn commit(&self, mut tx: Tx) -> Result<(), StorageError> {
            tx.0.commits += 1;
            *self.0.lock().unwrap() = tx.0;
            Ok(())
        }
    }

    impl SyncRepository<Tx> for Fake {
        async fn next_event_seq(&self, _: &mut Tx, _: UserId) -> Result<EventSeq, SyncError> {
            unreachable!()
        }
        async fn insert_event(
            &self,
            tx: &mut Tx,
            user: UserId,
            seq: EventSeq,
            event: &NewUserEvent,
        ) -> Result<(), SyncError> {
            tx.0.events.push((user, seq, event.clone()));
            Ok(())
        }
        async fn page_events(
            &self,
            _: &mut Tx,
            _: UserId,
            _: EventSeq,
            _: usize,
        ) -> Result<Vec<UserEvent>, SyncError> {
            unreachable!()
        }
        async fn head(&self, _: &mut Tx, _: UserId) -> Result<EventSeq, SyncError> {
            unreachable!()
        }
    }

    impl SyncReceiptRepository<Tx> for Fake {
        async fn cursor_bounds(&self, tx: &mut Tx, _: UserId) -> Result<CursorBounds, SyncError> {
            Ok(CursorBounds {
                head: EventSeq(tx.0.head),
                pruned_before_seq: EventSeq(tx.0.pruned),
            })
        }
        async fn reserve_event_seqs(
            &self,
            tx: &mut Tx,
            user: UserId,
            count: u64,
        ) -> Result<EventSeq, SyncError> {
            tx.0.reserved_order.push((user, count));
            Ok(EventSeq(10 + count))
        }
    }

    impl DeviceAckRepository<Tx> for Fake {
        async fn lock_for_ack(
            &self,
            tx: &mut Tx,
            _: UserId,
        ) -> Result<Vec<DeviceAckState>, DevicesError> {
            Ok(tx.0.devices.clone())
        }
        async fn advance_acked_cursor(
            &self,
            tx: &mut Tx,
            _: UserId,
            device_id: DeviceId,
            cursor: EventSeq,
        ) -> Result<(), DevicesError> {
            let dev = tx.0.devices.iter_mut().find(|d| d.id == device_id).unwrap();
            dev.acked_event_seq = dev.acked_event_seq.max(cursor);
            Ok(())
        }
    }

    impl ConversationDeliveryRepository<Tx> for Fake {
        async fn lock_advancing_members(
            &self,
            _: &mut Tx,
            _: UserId,
            ids: &[ConversationId],
            _: EventSeq,
        ) -> Result<Vec<AdvancingMember>, StorageError> {
            Ok(ids
                .iter()
                .map(|&conversation_id| AdvancingMember {
                    conversation_id,
                    last_delivered_sequence: SequenceNumber(0),
                })
                .collect())
        }
        async fn advance_delivered_sequences(
            &self,
            tx: &mut Tx,
            _: UserId,
            updates: &[(ConversationId, SequenceNumber)],
        ) -> Result<(), StorageError> {
            for &(conv, seq) in updates {
                tx.0.delivered.insert(conv.0, seq);
            }
            Ok(())
        }
    }

    impl DeliverySnapshotRepository<Tx> for Fake {
        async fn discover_candidates(
            &self,
            tx: &mut Tx,
            _: UserId,
            _: EventSeq,
            _: EventSeq,
        ) -> Result<DeliveryCandidateSnapshot, StorageError> {
            Ok(DeliveryCandidateSnapshot {
                head: EventSeq(tx.0.head),
                pruned_before_seq: EventSeq(tx.0.pruned),
                conversation_ids: tx.0.candidates.clone(),
            })
        }
        async fn recompute_and_check_pruning(
            &self,
            tx: &mut Tx,
            _: UserId,
            _: EventSeq,
            _: &[AdvancingMember],
        ) -> Result<DeliveryRecomputeSnapshot, StorageError> {
            self.0.lock().unwrap().recompute_calls += 1;
            let pruned = tx.0.recompute_pruned_override.unwrap_or(tx.0.pruned);
            Ok(DeliveryRecomputeSnapshot {
                head: EventSeq(tx.0.head),
                pruned_before_seq: EventSeq(pruned),
                targets: tx.0.targets.clone(),
            })
        }
    }

    impl OutboxWriter<Tx> for Fake {
        async fn insert_rows(&self, tx: &mut Tx, rows: &[OutboxRow]) -> Result<(), OutboxError> {
            tx.0.outbox.extend_from_slice(rows);
            Ok(())
        }
    }

    impl ReceiptsPorts for Fake {
        type Uow = Fake;
        type Devices = Fake;
        type Conversations = Fake;
        type Sync = Fake;
        type Snapshots = Fake;
        type Outbox = Fake;
        fn uow(&self) -> &Self {
            self
        }
        fn devices(&self) -> &Self {
            self
        }
        fn conversations(&self) -> &Self {
            self
        }
        fn sync(&self) -> &Self {
            self
        }
        fn snapshots(&self) -> &Self {
            self
        }
        fn outbox(&self) -> &Self {
            self
        }
    }

    fn uid(n: u128) -> UserId {
        UserId(Uuid::from_u128(n))
    }
    fn did(n: u128) -> DeviceId {
        DeviceId(Uuid::from_u128(n))
    }
    fn cid(n: u128) -> ConversationId {
        ConversationId(Uuid::from_u128(n))
    }
    fn mid(n: u128) -> MessageId {
        MessageId(Uuid::from_u128(n))
    }

    #[tokio::test]
    async fn zero_candidates_still_runs_final_pruning_check_and_rolls_back_on_prune() {
        let fake = Fake::default();
        {
            let mut s = fake.0.lock().unwrap();
            s.head = 50;
            s.devices.push(DeviceAckState {
                id: did(1),
                acked_event_seq: EventSeq(10),
                revoked_at: None,
            });
            s.recompute_pruned_override = Some(40);
        }
        let svc = ReceiptsService::new(fake.clone());
        let err = svc
            .ack_cursor(uid(1), did(1), EventSeq(30))
            .await
            .unwrap_err();
        assert_eq!(err, ReceiptsError::ResetRequired { head: EventSeq(50) });
        let s = fake.0.lock().unwrap();
        assert_eq!(s.recompute_calls, 1);
        assert_eq!(s.commits, 0);
        assert_eq!(s.devices[0].acked_event_seq, EventSeq(10));
    }

    #[tokio::test]
    async fn senders_locked_once_in_sorted_order_and_revoked_device_rejected() {
        let fake = Fake::default();
        {
            let mut s = fake.0.lock().unwrap();
            s.head = 20;
            s.devices.push(DeviceAckState {
                id: did(1),
                acked_event_seq: EventSeq(0),
                revoked_at: None,
            });
            s.devices.push(DeviceAckState {
                id: did(2),
                acked_event_seq: EventSeq(5),
                revoked_at: Some(OffsetDateTime::UNIX_EPOCH),
            });
            s.candidates = vec![cid(1), cid(2), cid(3)];
            s.targets = vec![
                DeliveryReceiptTarget {
                    conversation_id: cid(1),
                    covered_seq: SequenceNumber(2),
                    peer_message: Some(PeerMessageRef {
                        message_id: mid(101),
                        sender_id: uid(30),
                        sequence_number: SequenceNumber(2),
                    }),
                },
                DeliveryReceiptTarget {
                    conversation_id: cid(2),
                    covered_seq: SequenceNumber(4),
                    peer_message: Some(PeerMessageRef {
                        message_id: mid(102),
                        sender_id: uid(10),
                        sequence_number: SequenceNumber(4),
                    }),
                },
                DeliveryReceiptTarget {
                    conversation_id: cid(3),
                    covered_seq: SequenceNumber(3),
                    peer_message: Some(PeerMessageRef {
                        message_id: mid(103),
                        sender_id: uid(30),
                        sequence_number: SequenceNumber(3),
                    }),
                },
            ];
        }
        let svc = ReceiptsService::new(fake.clone());
        assert_eq!(
            svc.ack_cursor(uid(1), did(2), EventSeq(10)).await,
            Err(ReceiptsError::DeviceInactive)
        );
        let outcome = svc.ack_cursor(uid(1), did(1), EventSeq(10)).await.unwrap();
        assert_eq!(outcome.prev_max, EventSeq(5));
        assert_eq!(outcome.advanced_conversations, 3);
        assert_eq!(outcome.receipts_emitted, 3);
        let s = fake.0.lock().unwrap();
        assert_eq!(s.reserved_order, vec![(uid(10), 1), (uid(30), 2)]);
        assert_eq!(s.events.len(), 3);
        assert!(s.events.iter().all(|(_, _, e)| e.actor_id == Some(uid(1))));
        assert_eq!(s.outbox.len(), 2);
    }
}
