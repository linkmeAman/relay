//! Receipts module application service (ARC-019, BE-006, BE-023, PRO-040, ADR-053).

use std::collections::BTreeMap;

use relay_domain::{ConversationId, DeviceId, EventSeq, SequenceNumber, UserId};

use crate::{
    infrastructure::outbox::{OutboxRow, OutboxWriter, Topic, WakePayload},
    modules::{
        conversations::{
            ConversationDeliveryRepository, ConversationReadRepository, ConversationRepository,
        },
        devices::{DeviceAckRepository, DeviceAuthorizationReader, InactiveCause},
        sync::{EventType, NewUserEvent, RESET_THRESHOLD, SyncReceiptRepository, SyncRepository},
        uow::{StorageError, UnitOfWork},
    },
};

use super::{
    error::ReceiptsError,
    model::{AckOutcome, ReadOutcome},
    ports::{DeliverySnapshotRepository, ReceiptsPorts, Tx},
};

/// Application service turning device `sync.ack` cursors into cumulative `message.delivered` receipts
/// and read markers into cumulative `message.read` receipts.
///
/// # Global Lock Order (`BE-006`, `ADR-053`)
///
/// | Tx | Locks Held (in acquisition order) | Locks Awaited / Contention Target |
/// |---|---|---|
/// | `register(U)` | `users(U)` (`INSERT`) -> `users(U) FOR NO KEY UPDATE` -> `email_codes` | `users(U)` (auth ops, `send`, `stop`, `open_direct`) |
/// | `resend` / `reset_req(U)` | plain `SELECT` `email_codes`; if allowed: `users(U) FOR NO KEY UPDATE` -> recheck `email_codes` -> `email_codes` | `users(U)` (auth ops, `send`, `stop`, `open_direct`; allowed requests only) |
/// | `verify_email(U)` | `users(U) FOR NO KEY UPDATE` -> `email_codes FOR UPDATE` -> `users(U) UPDATE` (`NO KEY`) -> `devices(U) FOR UPDATE` (`id ASC`) -> `sessions` | `users(U)` (auth, `send`, `stop`, `open_direct`), `devices(U)` (`refresh`/`revoke`/`ack`/`send` `KEY SHARE`), `sessions` (`refresh`) |
/// | `login(U)` | `users(U) FOR NO KEY UPDATE` -> `devices(U)` (`INSERT`, `UPDATE`) -> `sessions` (`INSERT`) | `users(U)` (auth ops, `send`, `stop`, `open_direct`) |
/// | `confirm_password_reset(U)` | `users(U) FOR NO KEY UPDATE` -> `email_codes FOR UPDATE` -> `users(U) UPDATE` (`NO KEY`) -> `devices(U) FOR UPDATE` (`id ASC`) -> `sessions` | `users(U)` (auth, `send`, `stop`, `open_direct`), `devices(U)` (`refresh`/`revoke`/`ack`/`send` `KEY SHARE`), `sessions` (`refresh`) |
/// | `refresh(D)` | `devices(D) FOR UPDATE OF d` -> `sessions` (`UPDATE`, `INSERT`) -> `devices(D) UPDATE` | `devices(D)` (`reset`/`verify`/`revoke`/`ack`/`send` `KEY SHARE`), `sessions` (`reset`/`verify`/`revoke`) |
/// | `logout(D)` | `devices(D) FOR UPDATE` -> `sessions` (`UPDATE`) | `devices(D)` (registration, reset, verify, refresh, revoke), `sessions` (refresh) |
/// | `revoke_device(D)` | `devices(D) UPDATE` -> `sessions` | `devices(D)` (`reset`/`verify`/`refresh`/`ack`), `sessions` (`reset`/`verify`/`refresh`) |
/// | `open_direct(A, B)` | plain `SELECT` `conversations`; on miss: pair lock -> `users(A, B) FOR NO KEY UPDATE` (`id ASC`) -> plain `SELECT` `conversations` and `contact_stops` -> `conversations` -> `conversation_counters` + `conversation_members` -> `user_event_counters(user_id ASC)` -> `user_events` (`KEY SHARE` `users`) -> `outbox_events` | pair lock (`send`/`stop`/`open_direct`), `users(A, B)` (auth/`send`/`stop`/`open_direct`/deletion), `user_event_counters` (`send`/`ack`/`read`/`stop`) |
/// | `send(conv)` | pair lock (sorted IDs) -> plain `SELECT` `messages` -> `users(id ASC) FOR SHARE` -> plain `SELECT` `contact_stops` -> `conversation_counters(conv)` -> `messages` (`KEY SHARE` `conv,U,D`) -> `user_event_counters(user_id ASC)` -> `user_events` (`KEY SHARE` `users`) -> `outbox_events` | pair lock (`send`/`stop`/`open_direct`), `users` (auth ops, `stop`, `open_direct`, deletion; never another `send`), `conversation_counters` (`send`/`stop`), `devices(U)` (`KEY SHARE` vs `reset`/`verify`/`refresh`), `user_event_counters` (`send`/`ack`/`read`/`stop`/`open_direct`) |
/// | `ack(R)` | `devices(R) FOR NO KEY UPDATE` (`id ASC`) -> plain `SELECT` `users`/`devices`, `user_event_counters(R)` -> `conversation_members(conv ASC, R) FOR UPDATE` -> `user_event_counters(sender_id ASC)` -> `user_events` (`KEY SHARE` `users(S)`) -> `outbox_events` | `devices(R)` (`reset`/`verify`/`refresh`/`revoke`/`ack(R)`), `conversation_members(conv, R)` (`read(R)`/`stop(R, _)`), `user_event_counters(S)` (`send`/`ack`/`read`/`stop`/`open_direct`) |
/// | `read(conv, U)` | `conversation_members(conv, U) FOR UPDATE` -> plain `SELECT` `devices`/`users`, `conversation_counters`, members -> `user_event_counters(user_id ASC)` -> `user_events` (`KEY SHARE` `users` of each member) -> `outbox_events` | `conversation_members(conv, U)` (`ack(U)`/`read(U)`/`stop(U, _)`), `user_event_counters` (`send`/`ack`/`read`/`stop`/`open_direct`) |
/// | `stop(A, B)`, create or remove, by `A` (`ADR-063`) | shared eligibility barrier -> pair lock (sorted IDs) -> `users(A, B) FOR NO KEY UPDATE` (`id ASC`) -> plain `SELECT` `conversations` -> `conversation_counters(conv) FOR NO KEY UPDATE` -> `conversation_members(conv, A) FOR UPDATE` -> `contact_stops` (`INSERT` with `KEY SHARE` `users(A, B)`, or `DELETE`); on a change -> `user_event_counters(A)` -> `user_events` (`KEY SHARE` `users(A)`) -> `outbox_events`; without a chat, no counter or member row and no event | exclusive round barrier, pair lock (`send`/`stop`/`open_direct`), `users(A)`, `users(B)` (auth ops, `send`, `stop`, `open_direct`), `conversation_counters(conv)` (`send`), `conversation_members(conv, A)` (`ack(A)`/`read(conv, A)`), `user_event_counters(A)` (`send`/`ack`/`read`/`open_direct`) |
/// | `taste` membership changes | shared eligibility barrier -> `users(U) FOR NO KEY UPDATE` -> taste rows; no pair, device, session or counter lock | exclusive round barrier, `users(U)` |
/// | `taste` introduction reply | shared eligibility barrier -> pair lock -> `users(A, B) FOR NO KEY UPDATE` (`id ASC`) -> chat and event counters if created -> taste rows | exclusive round barrier, pair lock, users, event counters |
/// | `taste` left-period cleanup (`ADR-064`) | shared eligibility barrier -> `users(U) FOR NO KEY UPDATE` (or `users(A, B)` `id ASC` for expired open-pair intros) -> `taste_memberships` -> `taste_introductions` (`id ASC`); no pair, device, session or counter lock | exclusive round barrier, `users`, `taste_introductions` |
/// | `save_answers` | `users(U) FOR NO KEY UPDATE` -> `devices(D) FOR SHARE` -> `taste_cards FOR SHARE` (card ID order) -> `taste_answers` and `taste_answer_revisions`; no barrier | `users(U)`, `devices(D)`, `taste_cards` |
/// | chat report (`A`, `conv`) (ADR-072) | shared eligibility barrier -> plain `SELECT` members -> pair lock (sorted IDs `A, B`) -> `users(A, B) FOR NO KEY UPDATE` (`id ASC`) -> recheck chat and members -> if `B` reachable, `stop(A, B)` locks -> `chat_reports` (`INSERT` with `KEY SHARE` users and conversation) | exclusive round barrier, pair lock (send/stop/open/report), users (including deletion), chat and event counters (send/stop/receipts) |
/// | `taste` report (`A`, `intro`) (`ADR-063`, `ADR-069`) | shared eligibility barrier -> plain `SELECT` `taste_reports`/`taste_introductions` -> pair lock (sorted IDs `A, B`) -> `users(A, B) FOR NO KEY UPDATE` (`id ASC`) -> if not yet reported, `RELAY_CONTACT_STOPS` on and `B` reachable: `stop(A, B)` locks (`conversation_counters(conv)` -> `conversation_members(conv, A)` -> `contact_stops` -> `user_event_counters(A)` -> `user_events` -> `outbox_events`) -> `taste_reports` (`INSERT` with `KEY SHARE` `users(A, B)`) | exclusive round barrier, pair lock (`send`/`stop`/`open_direct`/`reply`/`report`), `users(A, B)` (auth ops, `send`, `stop`, `open_direct`), `conversation_counters(conv)` (`send`), `conversation_members(conv, A)` (`ack(A)`/`read(conv, A)`), `user_event_counters(A)` (`send`/`ack`/`read`/`open_direct`) |
/// | round save (`ADR-065`) | exclusive eligibility barrier -> plain eligibility reads and round writes; no pair or user row locks | shared eligibility changes |
/// | future account deletion, cleanup of one chat (`ADR-062`) | shared eligibility barrier -> pair lock (sorted IDs) -> `users(id ASC) FOR NO KEY UPDATE` -> `conversation_counters(conv)` -> `conversation_members` -> `user_event_counters(user_id ASC)`; no device or session rows | exclusive round barrier, pair lock, and the row locks of `send`, `stop`, `open_direct`, `ack` and `read` |
/// | `ack(R)` reading stops (`ADR-063`) | the `ack(R)` locks up to `conversation_members(conv ASC, R)` -> plain `SELECT` `contact_stops` in the recompute statement, never in the candidate search -> move positions, then `user_event_counters` | as `ack(R)`; never the pair lock |
/// | `read(conv, U)` reading stops (`ADR-063`) | `conversation_members(conv, U) FOR UPDATE` -> plain `SELECT` `contact_stops` in a later statement -> move the position, then `user_event_counters` | as `read(conv, U)`; never the pair lock or the chat counter |
/// | Future immediate deletion (`ADR-062`) | shared eligibility barrier -> `users(U) FOR NO KEY UPDATE` -> `devices(U)` in ID order -> ensure and lock `user_event_counters(U)` -> tombstone -> sessions | `ack(U)` takes devices before the counter; never take member locks after the counter |
/// | `remove_access_in(U)` (`ADR-062`) | `users(U) FOR NO KEY UPDATE` -> devices by ID -> bounded sessions -> push attempts (`SKIP LOCKED`) | refresh and ack take device first; never wait on a push worker while holding device locks |
/// | `nothing_left(U)` (`ADR-062`) | plain reads only | no row locks; caller verifies after cleanup has settled |
/// | push registration (`ADR-041`) | digest advisory lock (when setting an address), discover owner, lock caller and owner devices in ID order, recheck owner, lock session and recheck eligibility | digest advisory lock (concurrent registration of the same digest); logout and revocation lock devices before sessions; never lock push attempts |
/// | `push_address_cleanup` (`ADR-041`) | plain `SELECT` `devices` (`LIMIT 1000`) -> `devices` in ID order `FOR NO KEY UPDATE` -> `devices` `UPDATE` (`NO KEY`, checks generation and timestamp) | `devices` (`register`/`revoke`/`reset`/`verify`/`refresh`/`ack`/`deletion` in ID order); never locks `sessions` or `push_attempts` |
/// | `remove_events_in(U)` (`ADR-062`) | `users(U) FOR NO KEY UPDATE` -> existing `user_event_counters(U)` -> outbox rows (`SKIP LOCKED`) -> events -> counter | receipt counter; never wait for an outbox worker while holding these locks or take member locks after the counter |
/// | push handover of one job (`ADR-059`) | `outbox_events` (one `push` row, `SKIP LOCKED`) -> plain `SELECT` `push_delivery_control` -> `outbox_events` `UPDATE` | never waits for a row lock; `remove_events_in` skips the held row and comes back |
/// | recording a failed push handover (`ADR-059`) | `outbox_events` (one row, `UPDATE`) and nothing else | `outbox_events` (another push worker, `remove_events_in`); holds no lock while waiting |
/// | Removal of stops and Memes data (`ADR-062`, `ADR-063`, `ADR-064`) | shared eligibility barrier -> `users(U) FOR NO KEY UPDATE` -> `contact_stops` (`from_user, to_user, reason` ASC) -> `taste_matches` (`user_a, user_b` ASC) -> `taste_introductions` (`id` ASC) -> `taste` period rows; no pair lock and never the other user's row | exclusive round barrier, `users(U)`, shared stops/taste rows (in PK order only), `reply` (waits on `users(U)` before taste rows) |
///
/// `send`, `ack`, `read` and chat listing do not change eligibility and take no eligibility barrier. `open_direct`
/// takes none on purpose, although two people with a chat are no longer introduced: a round can still save such a
/// pair, and a match then reuses the chat that appeared after the selection (`ADR-065`, "Match").
/// Account deletion also removes sessions and devices, in a transaction of its own (`ADR-062`, "Removal").
///
/// Receipts reserve each counter in a savepoint, then read the tombstone in a separate statement.
/// Deleted recipients roll back the reservation; live recipients keep the lock until commit.
///
/// Stops and receipts coordinate positions at the creator's member row and can contend on event counters.
/// Every auth row above that locks
/// `users(U)` can also wait for a `send`, `stop` or `open_direct` with `U`. `stop` and
/// `open_direct` take no device or session row; `send` takes only the message insert's
/// `KEY SHARE` on the sender's device after `users(U)` (`refresh` may hold `devices(D)` first,
/// then waits only for `sessions`, never for `send`'s locks).
///
/// `users.rs` uses `FOR NO KEY UPDATE` instead of `FOR UPDATE`: auth stays serialized with itself
/// while `FOR KEY SHARE` from `messages` / `user_events` / `user_event_counters` never blocks on
/// auth, eliminating the `ack` / `read` / `reset` cycle. `send` now waits for auth on `users`
/// (`FOR SHARE` vs `FOR NO KEY UPDATE`), so the 3-way `ack` / `send` / `reset` cycle is avoided
/// because `send` locks `users` before taking any counter (`conversation_counters` or
/// `user_event_counters`). `ack(R)` never locks `users(R)`: it only reads that row, and
/// `user_events.actor_id` has no FK (`ADR-053`).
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

        // 1. Lock all devices of `caller` (active + revoked) ordered by id FOR NO KEY UPDATE.
        let devices = self
            .ports
            .devices()
            .lock_for_ack(&mut tx, caller)
            .await
            .map_err(|_| StorageError)?;

        // 2. Refuse an inactive caller before the cursor is looked at, so every cursor value gets
        // the same answer. The row lock serializes this with a device revocation. A user deletion
        // is not serialized: this statement's snapshot decides, and a deletion committed later is
        // ordered after the ack.
        self.require_active(&mut tx, caller, caller_device).await?;
        let caller_dev = devices
            .iter()
            .find(|d| d.id == caller_device)
            .ok_or(ReceiptsError::Inactive(InactiveCause::UnknownDevice))?;

        // 3. Plain read of head and pruned floor without further locks.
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

        // 4. One-snapshot candidate discovery + pruned floor check (recovery search if prev_max < floor).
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

        // 5. Lock only advancing member rows ordered by conversation_id ASC, recompute, and run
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
        let mut by_sender: BTreeMap<[u8; 16], (UserId, Vec<NewUserEvent>)> = BTreeMap::new();
        for target in recomputed.targets {
            if let Some(msg) = target.peer_message {
                by_sender
                    .entry(*msg.sender_id.0.as_bytes())
                    .or_insert_with(|| (msg.sender_id, Vec::new()))
                    .1
                    .push(NewUserEvent {
                        event_type: EventType::MessageDelivered,
                        conversation_id: Some(target.conversation_id),
                        message_id: Some(msg.message_id),
                        sequence_number: Some(msg.sequence_number),
                        actor_id: Some(caller),
                    });
            }
        }

        let mut outbox_rows = Vec::with_capacity(by_sender.len());
        let mut receipts_emitted = 0usize;
        for (_, (sender_id, events)) in by_sender {
            if let Some(wake) = self.append_events(&mut tx, sender_id, &events).await? {
                outbox_rows.push(wake);
                receipts_emitted += events.len();
            }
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

    /// Moves the caller's read position in one conversation forward and tells every member, the
    /// caller's own devices included, in one transaction (`BE-024`, `BE-025`, `PRO-040`).
    /// During the caller's own stop, only the caller's devices are told.
    ///
    /// Reading never moves a delivery position: only `sync.ack` does (`BE-023`).
    pub async fn mark_read(
        &self,
        caller: UserId,
        caller_device: DeviceId,
        conversation_id: ConversationId,
        requested: SequenceNumber,
    ) -> Result<ReadOutcome, ReceiptsError> {
        let conversations = self.ports.conversations();
        let mut tx = self.ports.uow().begin().await?;

        // The member lock comes first, so the checks below see everything committed while waiting.
        let stored = conversations
            .lock_read_cursor(&mut tx, conversation_id, caller)
            .await?;
        self.require_active(&mut tx, caller, caller_device).await?;
        let stored = stored.ok_or(ReceiptsError::NotFound)?;
        let head = conversations
            .committed_head(&mut tx, conversation_id)
            .await?;
        if requested > head {
            return Err(ReceiptsError::InvalidReadSequence);
        }
        if requested <= stored {
            self.ports.uow().commit(tx).await?;
            return Ok(ReadOutcome {
                last_read_sequence: stored,
                advanced: false,
            });
        }

        let stopped = conversations
            .has_receipt_stop(&mut tx, conversation_id, caller)
            .await?;
        conversations
            .advance_read_cursor(&mut tx, conversation_id, caller, requested)
            .await?;
        let mut members = conversations.members(&mut tx, conversation_id).await?;
        if stopped {
            members.retain(|member| *member == caller);
        }
        members.sort_unstable_by_key(|user| user.0);
        let event = [NewUserEvent {
            event_type: EventType::MessageRead,
            conversation_id: Some(conversation_id),
            message_id: None,
            sequence_number: Some(requested),
            actor_id: Some(caller),
        }];
        let mut wakes = Vec::with_capacity(members.len());
        for member in members {
            if let Some(wake) = self.append_events(&mut tx, member, &event).await? {
                wakes.push(wake);
            }
        }
        self.ports
            .outbox()
            .insert_rows(&mut tx, &wakes)
            .await
            .map_err(|_| StorageError)?;

        self.ports.uow().commit(tx).await?;
        Ok(ReadOutcome {
            last_read_sequence: requested,
            advanced: true,
        })
    }

    /// Refuses a caller whose device or user is not active; takes no lock of its own.
    async fn require_active(
        &self,
        tx: &mut Tx<P>,
        caller: UserId,
        caller_device: DeviceId,
    ) -> Result<(), ReceiptsError> {
        let cause = self
            .ports
            .devices()
            .inactive_cause(tx, caller, caller_device)
            .await
            .map_err(|_| StorageError)?;
        cause.map_or(Ok(()), |cause| Err(ReceiptsError::Inactive(cause)))
    }

    /// Locks `user`'s event counter once, appends `events` in order, and returns the wake row
    /// for the new head. Callers with several users must call it in ascending `user_id` order.
    async fn append_events(
        &self,
        tx: &mut Tx<P>,
        user: UserId,
        events: &[NewUserEvent],
    ) -> Result<Option<OutboxRow>, StorageError> {
        let count = u64::try_from(events.len()).map_err(|_| StorageError)?;
        let Some(head) = self
            .ports
            .sync()
            .reserve_event_seqs(tx, user, count)
            .await
            .map_err(|_| StorageError)?
        else {
            return Ok(None);
        };
        let first = head
            .0
            .checked_sub(count)
            .and_then(|base| base.checked_add(1))
            .ok_or(StorageError)?;
        for (seq, event) in (first..).zip(events) {
            self.ports
                .sync()
                .insert_event(tx, user, EventSeq(seq), event)
                .await
                .map_err(|_| StorageError)?;
        }
        Ok(Some(OutboxRow {
            topic: Topic::Wake,
            user_id: user,
            payload: WakePayload { event_head: head },
        }))
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::{
        infrastructure::outbox::OutboxError,
        modules::{
            conversations::{
                AdvancingMember, Conversation, ConversationSummary, CreateDirectError, DirectKey,
            },
            devices::{DeviceAckState, DevicesError},
            receipts::model::{
                DeliveryCandidateSnapshot, DeliveryReceiptTarget, DeliveryRecomputeSnapshot,
                PeerMessageRef,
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
        read: BTreeMap<(Uuid, Uuid), SequenceNumber>,
        conversation_head: u64,
        fail_outbox: bool,
        user_deleted: bool,
        fail_authorization: bool,
        /// A revocation that commits while the ack waits for this device's row lock.
        revoked_while_waiting: Option<DeviceId>,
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
        ) -> Result<Option<EventSeq>, SyncError> {
            tx.0.reserved_order.push((user, count));
            Ok(Some(EventSeq(10 + count)))
        }
    }

    impl DeviceAckRepository<Tx> for Fake {
        async fn lock_for_ack(
            &self,
            tx: &mut Tx,
            _: UserId,
        ) -> Result<Vec<DeviceAckState>, DevicesError> {
            if let Some(id) = tx.0.revoked_while_waiting.take() {
                let dev = tx.0.devices.iter_mut().find(|d| d.id == id).unwrap();
                dev.revoked_at = Some(OffsetDateTime::UNIX_EPOCH);
            }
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

    impl DeviceAuthorizationReader<Tx> for Fake {
        async fn inactive_cause(
            &self,
            tx: &mut Tx,
            _: UserId,
            device_id: DeviceId,
        ) -> Result<Option<InactiveCause>, DevicesError> {
            if tx.0.fail_authorization {
                return Err(DevicesError::Storage(StorageError));
            }
            if tx.0.user_deleted {
                return Ok(Some(InactiveCause::UserDeleted));
            }
            Ok(match tx.0.devices.iter().find(|d| d.id == device_id) {
                None => Some(InactiveCause::UnknownDevice),
                Some(d) if d.revoked_at.is_some() => Some(InactiveCause::DeviceRevoked),
                Some(_) => None,
            })
        }
    }

    impl ConversationReadRepository<Tx> for Fake {
        async fn lock_read_cursor(
            &self,
            tx: &mut Tx,
            conversation_id: ConversationId,
            user_id: UserId,
        ) -> Result<Option<SequenceNumber>, StorageError> {
            Ok(tx.0.read.get(&(conversation_id.0, user_id.0)).copied())
        }
        async fn has_receipt_stop(
            &self,
            _: &mut Tx,
            _: ConversationId,
            _: UserId,
        ) -> Result<bool, StorageError> {
            Ok(false)
        }
        async fn committed_head(
            &self,
            tx: &mut Tx,
            _: ConversationId,
        ) -> Result<SequenceNumber, StorageError> {
            Ok(SequenceNumber(tx.0.conversation_head))
        }
        async fn advance_read_cursor(
            &self,
            tx: &mut Tx,
            conversation_id: ConversationId,
            user_id: UserId,
            sequence: SequenceNumber,
        ) -> Result<(), StorageError> {
            let cursor = tx.0.read.get_mut(&(conversation_id.0, user_id.0)).unwrap();
            *cursor = (*cursor).max(sequence);
            Ok(())
        }
    }

    impl ConversationRepository<Tx> for Fake {
        async fn next_sequence(
            &self,
            _: &mut Tx,
            _: ConversationId,
        ) -> Result<SequenceNumber, StorageError> {
            unreachable!()
        }
        async fn find_direct(
            &self,
            _: &mut Tx,
            _: &DirectKey,
        ) -> Result<Option<Conversation>, StorageError> {
            unreachable!()
        }
        async fn create_direct(
            &self,
            _: &mut Tx,
            _: ConversationId,
            _: &DirectKey,
            _: UserId,
            _: UserId,
        ) -> Result<Conversation, CreateDirectError> {
            unreachable!()
        }
        /// Returned highest first, so the service has to sort before it locks counters.
        async fn members(
            &self,
            tx: &mut Tx,
            id: ConversationId,
        ) -> Result<Vec<UserId>, StorageError> {
            Ok(tx
                .0
                .read
                .keys()
                .filter(|(conv, _)| *conv == id.0)
                .map(|&(_, user)| UserId(user))
                .rev()
                .collect())
        }
        async fn is_member(
            &self,
            _: &mut Tx,
            _: ConversationId,
            _: UserId,
        ) -> Result<bool, StorageError> {
            unreachable!()
        }
        async fn list_for_user(
            &self,
            _: &mut Tx,
            _: UserId,
            _: i64,
        ) -> Result<Vec<ConversationSummary>, StorageError> {
            unreachable!()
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
            if tx.0.fail_outbox {
                return Err(StorageError.into());
            }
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
            Err(ReceiptsError::Inactive(InactiveCause::DeviceRevoked))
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

    /// Device 1 is active, device 2 is revoked, device 3 does not exist. The log is long enough
    /// for a stale cursor, and device 1 has acknowledged up to 1,500.
    fn ack_fake() -> Fake {
        let fake = Fake::default();
        {
            let mut s = fake.0.lock().unwrap();
            s.head = RESET_THRESHOLD + 1_000;
            for (n, revoked_at) in [(1, None), (2, Some(OffsetDateTime::UNIX_EPOCH))] {
                s.devices.push(DeviceAckState {
                    id: did(n),
                    acked_event_seq: EventSeq(RESET_THRESHOLD + 500),
                    revoked_at,
                });
            }
        }
        fake
    }

    const ADVANCING: EventSeq = EventSeq(RESET_THRESHOLD + 600);
    const EQUAL: EventSeq = EventSeq(RESET_THRESHOLD + 500);
    const STALE: EventSeq = EventSeq(5);
    const ABOVE_HEAD: EventSeq = EventSeq(RESET_THRESHOLD + 1_001);

    fn assert_no_ack_effect(fake: &Fake) {
        let s = fake.0.lock().unwrap();
        assert_eq!(s.commits, 0);
        assert!(s.devices.iter().all(|d| d.acked_event_seq == EQUAL));
        assert!(s.events.is_empty() && s.outbox.is_empty());
    }

    #[tokio::test]
    async fn ack_names_the_refusal_cause_for_every_cursor() {
        for (device, user_deleted, cause) in [
            (did(2), false, InactiveCause::DeviceRevoked),
            (did(1), true, InactiveCause::UserDeleted),
            (did(3), false, InactiveCause::UnknownDevice),
        ] {
            let fake = ack_fake();
            fake.0.lock().unwrap().user_deleted = user_deleted;
            let svc = ReceiptsService::new(fake.clone());
            for cursor in [ADVANCING, EQUAL, STALE, ABOVE_HEAD] {
                assert_eq!(
                    svc.ack_cursor(uid(1), device, cursor).await,
                    Err(ReceiptsError::Inactive(cause)),
                    "{cause:?} at {cursor:?}"
                );
            }
            assert_no_ack_effect(&fake);
        }
    }

    #[tokio::test]
    async fn active_caller_keeps_the_cursor_answers() {
        let fake = ack_fake();
        let svc = ReceiptsService::new(fake.clone());
        assert_eq!(
            svc.ack_cursor(uid(1), did(1), STALE).await,
            Err(ReceiptsError::ResetRequired {
                head: EventSeq(RESET_THRESHOLD + 1_000)
            })
        );
        assert_eq!(
            svc.ack_cursor(uid(1), did(1), ABOVE_HEAD).await,
            Err(ReceiptsError::InvalidCursor)
        );
        assert_no_ack_effect(&fake);
        for cursor in [EQUAL, ADVANCING] {
            let outcome = svc.ack_cursor(uid(1), did(1), cursor).await.unwrap();
            assert_eq!(outcome.prev_max, EQUAL);
            assert_eq!(
                fake.0.lock().unwrap().devices[0].acked_event_seq,
                cursor,
                "an accepted ack stores its cursor"
            );
        }
    }

    #[tokio::test]
    async fn ack_checks_the_caller_after_the_device_lock() {
        for cursor in [ADVANCING, EQUAL, STALE, ABOVE_HEAD] {
            let fake = ack_fake();
            fake.0.lock().unwrap().revoked_while_waiting = Some(did(1));
            assert_eq!(
                ReceiptsService::new(fake.clone())
                    .ack_cursor(uid(1), did(1), cursor)
                    .await,
                Err(ReceiptsError::Inactive(InactiveCause::DeviceRevoked)),
                "revoked while waiting, at {cursor:?}"
            );
            assert_no_ack_effect(&fake);
        }
    }

    #[tokio::test]
    async fn failed_authorization_read_is_a_storage_error_and_not_a_refusal() {
        let fake = ack_fake();
        fake.0.lock().unwrap().fail_authorization = true;
        let svc = ReceiptsService::new(fake.clone());
        for cursor in [ADVANCING, EQUAL, STALE, ABOVE_HEAD] {
            assert_eq!(
                svc.ack_cursor(uid(1), did(1), cursor).await,
                Err(ReceiptsError::Storage(StorageError))
            );
        }
        assert_no_ack_effect(&fake);

        let fake = read_fake();
        fake.0.lock().unwrap().fail_authorization = true;
        assert_eq!(
            ReceiptsService::new(fake.clone())
                .mark_read(uid(1), did(1), cid(1), SequenceNumber(3))
                .await,
            Err(ReceiptsError::Storage(StorageError))
        );
        assert_eq!(fake.0.lock().unwrap().commits, 0);
    }

    /// User 1 and user 2 share chat 1 with five messages; device 1 is active, device 2 is revoked.
    fn read_fake() -> Fake {
        let fake = Fake::default();
        {
            let mut s = fake.0.lock().unwrap();
            for (n, revoked_at) in [(1, None), (2, Some(OffsetDateTime::UNIX_EPOCH))] {
                s.devices.push(DeviceAckState {
                    id: did(n),
                    acked_event_seq: EventSeq(0),
                    revoked_at,
                });
            }
            s.conversation_head = 5;
            for user in [uid(1), uid(2)] {
                s.read.insert((cid(1).0, user.0), SequenceNumber(0));
            }
        }
        fake
    }

    #[tokio::test]
    async fn mark_read_tells_members_in_sorted_order_and_repeats_write_nothing() {
        let fake = read_fake();
        let svc = ReceiptsService::new(fake.clone());
        let read = |n| svc.mark_read(uid(2), did(1), cid(1), SequenceNumber(n));
        assert_eq!(
            read(3).await,
            Ok(ReadOutcome {
                last_read_sequence: SequenceNumber(3),
                advanced: true
            })
        );
        for repeated in [3, 1, 0] {
            assert_eq!(
                read(repeated).await,
                Ok(ReadOutcome {
                    last_read_sequence: SequenceNumber(3),
                    advanced: false
                })
            );
        }
        let s = fake.0.lock().unwrap();
        assert_eq!(s.reserved_order, vec![(uid(1), 1), (uid(2), 1)]);
        let event = NewUserEvent {
            event_type: EventType::MessageRead,
            conversation_id: Some(cid(1)),
            message_id: None,
            sequence_number: Some(SequenceNumber(3)),
            actor_id: Some(uid(2)),
        };
        assert_eq!(
            s.events,
            vec![
                (uid(1), EventSeq(11), event.clone()),
                (uid(2), EventSeq(11), event)
            ]
        );
        assert_eq!(s.outbox.len(), 2);
        assert!(
            s.outbox
                .iter()
                .all(|row| row.topic == Topic::Wake && row.payload.event_head == EventSeq(11))
        );
        assert!(s.delivered.is_empty());
    }

    #[tokio::test]
    async fn mark_read_rejections_and_write_failure_commit_nothing() {
        let fake = read_fake();
        let svc = ReceiptsService::new(fake.clone());
        for (user, device, conv, seq, expected) in [
            (1, 1, 1, 6, ReceiptsError::InvalidReadSequence),
            (1, 1, 1, u64::MAX, ReceiptsError::InvalidReadSequence),
            (
                1,
                2,
                1,
                3,
                ReceiptsError::Inactive(InactiveCause::DeviceRevoked),
            ),
            (
                1,
                2,
                1,
                0,
                ReceiptsError::Inactive(InactiveCause::DeviceRevoked),
            ),
            (3, 1, 1, 3, ReceiptsError::NotFound),
            (1, 1, 9, 3, ReceiptsError::NotFound),
        ] {
            assert_eq!(
                svc.mark_read(uid(user), did(device), cid(conv), SequenceNumber(seq))
                    .await,
                Err(expected)
            );
        }
        fake.0.lock().unwrap().fail_outbox = true;
        assert_eq!(
            svc.mark_read(uid(1), did(1), cid(1), SequenceNumber(3))
                .await,
            Err(ReceiptsError::Storage(StorageError))
        );
        let s = fake.0.lock().unwrap();
        assert_eq!(s.commits, 0);
        assert!(s.read.values().all(|seq| *seq == SequenceNumber(0)));
        assert!(s.events.is_empty() && s.outbox.is_empty());
    }
}
