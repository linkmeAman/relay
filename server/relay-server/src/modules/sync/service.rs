//! Sync module application service: transactional append and cursor-based paging (ADR-015, BE-012..BE-015).

use relay_domain::{EventSeq, UserId};

use crate::modules::uow::UnitOfWork;

use super::{
    error::{SyncError, UnrepresentableReason},
    model::{EventPage, NewUserEvent},
    ports::SyncRepository,
};

/// Maximum number of events returned per `SyncService::page` call.
pub const MAX_PAGE_LIMIT: usize = 100;

/// Maximum cursor lag (`head - after`) allowed before requiring a full client reset (ADR-015).
pub const RESET_THRESHOLD: u64 = 1_000;

/// Application service for appending to and paging per-user event logs.
pub struct SyncService<U, R> {
    uow: U,
    repo: R,
}

impl<U, R> SyncService<U, R>
where
    U: UnitOfWork,
    R: SyncRepository<U::Tx>,
{
    pub fn new(uow: U, repo: R) -> Self {
        Self { uow, repo }
    }

    /// Allocates the next per-user `EventSeq` and inserts `event` inside the caller's transaction.
    pub async fn append(
        &self,
        tx: &mut U::Tx,
        user: UserId,
        event: NewUserEvent,
    ) -> Result<EventSeq, SyncError> {
        let seq = self.repo.next_event_seq(tx, user).await?;
        self.repo.insert_event(tx, user, seq, &event).await?;
        Ok(seq)
    }

    /// Pages events strictly after `after` (clamping `limit` to `1..=MAX_PAGE_LIMIT`).
    ///
    /// Returns `SyncError::ResetRequired { head }` if the cursor is ahead or too far behind, or if
    /// the page holds an event without a wire form (`ADR-056`).
    pub async fn page(
        &self,
        user: UserId,
        after: EventSeq,
        limit: usize,
    ) -> Result<EventPage, SyncError> {
        let limit = limit.clamp(1, MAX_PAGE_LIMIT);
        let mut tx = self.uow.begin().await?;
        let mut head = self.repo.head(&mut tx, user).await?;
        if after > head || head.0.saturating_sub(after.0) > RESET_THRESHOLD {
            return Err(SyncError::ResetRequired { head });
        }
        let events = if after >= head {
            Vec::new()
        } else {
            match self.repo.page_events(&mut tx, user, after, limit).await {
                Ok(events) => events,
                Err(SyncError::Unrepresentable { event_seq, reason }) => {
                    // Read again: the event can be newer than the first read of the head.
                    let head = self.repo.head(&mut tx, user).await?;
                    return Err(reset_past(user, event_seq, reason, head));
                }
                Err(err) => return Err(err),
            }
        };
        if let Some(last) = events.last()
            && last.event_seq > head
        {
            head = last.event_seq;
        }
        self.uow.commit(tx).await?;
        let caught_up = events
            .last()
            .map_or(after >= head, |last| last.event_seq == head);
        Ok(EventPage {
            events,
            head,
            caught_up,
        })
    }
}

/// Decides how a client gets past an event without a wire form, and logs only the fields that
/// `ADR-056` allows.
fn reset_past(
    user: UserId,
    event_seq: EventSeq,
    reason: UnrepresentableReason,
    head: EventSeq,
) -> SyncError {
    if head < event_seq {
        tracing::error!(
            user_id = %user,
            event_seq = event_seq.0,
            reason = "counter_behind_event",
            "sync event counter needs repair"
        );
        return SyncError::CounterBehindEvent;
    }
    tracing::warn!(
        user_id = %user,
        event_seq = event_seq.0,
        reason = reason.as_str(),
        "sync reset past an event that cannot be sent"
    );
    SyncError::ResetRequired { head }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use crate::modules::{
        sync::model::{EventType, UserEvent},
        uow::{StorageError, UnitOfWork},
    };
    use relay_domain::{ConversationId, MessageId, SequenceNumber};
    use std::{
        collections::HashMap,
        sync::{Arc, Mutex},
        time::{Duration, UNIX_EPOCH},
    };
    use time::OffsetDateTime;
    use uuid::Uuid;

    type StoredEvent = Result<UserEvent, UnrepresentableReason>;
    type Commit = Box<dyn FnOnce(&mut FakeState) + Send>;

    #[derive(Default)]
    struct FakeState {
        counters: HashMap<UserId, u64>,
        events: HashMap<UserId, Vec<(EventSeq, StoredEvent)>>,
        head_reads: usize,
        page_reads: usize,
        /// Runs once after the next page read, like a commit by another transaction.
        after_page_read: Option<Commit>,
        fail_page_read: bool,
        fail_head_read: Option<usize>,
        committed_count: usize,
        rolled_back_count: usize,
        fail_next_seq: bool,
        fail_insert: bool,
    }

    struct FakeTx {
        state: Arc<Mutex<FakeState>>,
        committed: bool,
    }

    impl Drop for FakeTx {
        fn drop(&mut self) {
            if !self.committed {
                self.state.lock().unwrap().rolled_back_count += 1;
            }
        }
    }

    #[derive(Clone)]
    struct FakeUow {
        state: Arc<Mutex<FakeState>>,
    }

    impl UnitOfWork for FakeUow {
        type Tx = FakeTx;

        async fn begin(&self) -> Result<Self::Tx, StorageError> {
            Ok(FakeTx {
                state: Arc::clone(&self.state),
                committed: false,
            })
        }

        async fn commit(&self, mut tx: Self::Tx) -> Result<(), StorageError> {
            tx.committed = true;
            self.state.lock().unwrap().committed_count += 1;
            Ok(())
        }
    }

    #[derive(Clone)]
    struct FakeSyncRepo {
        state: Arc<Mutex<FakeState>>,
        now: OffsetDateTime,
    }

    impl SyncRepository<FakeTx> for FakeSyncRepo {
        async fn next_event_seq(
            &self,
            _tx: &mut FakeTx,
            user: UserId,
        ) -> Result<EventSeq, SyncError> {
            let mut state = self.state.lock().unwrap();
            if state.fail_next_seq {
                return Err(SyncError::Storage(StorageError));
            }
            let counter = state.counters.entry(user).or_insert(0);
            *counter += 1;
            Ok(EventSeq(*counter))
        }

        async fn insert_event(
            &self,
            _tx: &mut FakeTx,
            user: UserId,
            seq: EventSeq,
            event: &NewUserEvent,
        ) -> Result<(), SyncError> {
            let mut state = self.state.lock().unwrap();
            if state.fail_insert {
                return Err(SyncError::Storage(StorageError));
            }
            let stored = event
                .conversation_id
                .ok_or(UnrepresentableReason::MissingConversation)
                .map(|conversation_id| UserEvent {
                    user_id: user,
                    event_seq: seq,
                    event_type: event.event_type,
                    conversation_id,
                    message_id: event.message_id,
                    sequence_number: event.sequence_number,
                    actor_id: event.actor_id,
                    created_at: self.now,
                });
            state.events.entry(user).or_default().push((seq, stored));
            Ok(())
        }

        async fn page_events(
            &self,
            _tx: &mut FakeTx,
            user: UserId,
            after: EventSeq,
            limit: usize,
        ) -> Result<Vec<UserEvent>, SyncError> {
            let mut state = self.state.lock().unwrap();
            state.page_reads += 1;
            if state.fail_page_read {
                return Err(SyncError::Storage(StorageError));
            }
            let mut out: Vec<(EventSeq, StoredEvent)> = state
                .events
                .get(&user)
                .into_iter()
                .flatten()
                .filter(|(event_seq, _)| *event_seq > after)
                .cloned()
                .collect();
            if let Some(commit) = state.after_page_read.take() {
                commit(&mut state);
            }
            out.sort_by_key(|(event_seq, _)| *event_seq);
            out.truncate(limit);
            out.into_iter()
                .map(|(event_seq, stored)| {
                    stored.map_err(|reason| SyncError::Unrepresentable { event_seq, reason })
                })
                .collect()
        }

        async fn head(&self, _tx: &mut FakeTx, user: UserId) -> Result<EventSeq, SyncError> {
            let mut state = self.state.lock().unwrap();
            state.head_reads += 1;
            if state.fail_head_read == Some(state.head_reads) {
                return Err(SyncError::Storage(StorageError));
            }
            Ok(EventSeq(*state.counters.get(&user).unwrap_or(&0)))
        }
    }

    struct Harness {
        service: SyncService<FakeUow, FakeSyncRepo>,
        uow: FakeUow,
        state: Arc<Mutex<FakeState>>,
    }

    impl Harness {
        fn new() -> Self {
            let state = Arc::new(Mutex::new(FakeState::default()));
            let uow = FakeUow {
                state: Arc::clone(&state),
            };
            let repo = FakeSyncRepo {
                state: Arc::clone(&state),
                now: OffsetDateTime::from(UNIX_EPOCH + Duration::from_secs(1_700_000_000)),
            };
            let service = SyncService::new(uow.clone(), repo);
            Self {
                service,
                uow,
                state,
            }
        }

        async fn append_committed(&self, user: UserId, event: NewUserEvent) -> EventSeq {
            let mut tx = self.uow.begin().await.unwrap();
            let seq = self.service.append(&mut tx, user, event).await.unwrap();
            self.uow.commit(tx).await.unwrap();
            seq
        }

        /// Commits one event per item: a good one, or one that cannot be sent for this reason.
        async fn append_all(&self, user: UserId, rows: &[Option<UnrepresentableReason>]) {
            for bad in rows {
                let seq = self.append_committed(user, msg_event(1, 1, 1)).await;
                if let Some(reason) = bad {
                    let mut state = self.state.lock().unwrap();
                    let row = state.events.get_mut(&user).unwrap().last_mut().unwrap();
                    *row = (seq, Err(*reason));
                }
            }
        }

        /// Pages once and checks that the transaction was not committed.
        async fn page_error(&self, user: UserId, after: u64) -> SyncError {
            let before = {
                let mut state = self.state.lock().unwrap();
                state.head_reads = 0;
                state.page_reads = 0;
                (state.committed_count, state.rolled_back_count)
            };
            let err = self
                .service
                .page(user, EventSeq(after), 100)
                .await
                .unwrap_err();
            let state = self.state.lock().unwrap();
            assert_eq!(state.committed_count, before.0);
            assert_eq!(state.rolled_back_count, before.1 + 1);
            err
        }

        fn reads(&self) -> (usize, usize) {
            let state = self.state.lock().unwrap();
            (state.head_reads, state.page_reads)
        }
    }

    const GOOD: Option<UnrepresentableReason> = None;
    const UNKNOWN: Option<UnrepresentableReason> = Some(UnrepresentableReason::UnknownEventType);
    const NO_CONVERSATION: Option<UnrepresentableReason> =
        Some(UnrepresentableReason::MissingConversation);

    fn uid(n: u128) -> UserId {
        UserId(Uuid::from_u128(n))
    }

    fn msg_event(conv: u128, msg: u128, seq: u64) -> NewUserEvent {
        NewUserEvent {
            event_type: EventType::MessageNew,
            conversation_id: Some(ConversationId(Uuid::from_u128(conv))),
            message_id: Some(MessageId(Uuid::from_u128(msg))),
            sequence_number: Some(SequenceNumber(seq)),
            actor_id: None,
        }
    }

    #[tokio::test]
    async fn append_increments_per_user_independently() {
        let h = Harness::new();
        let alice = uid(1);
        let bob = uid(2);

        assert_eq!(
            h.append_committed(alice, msg_event(10, 100, 1)).await,
            EventSeq(1)
        );
        assert_eq!(
            h.append_committed(bob, msg_event(10, 101, 1)).await,
            EventSeq(1)
        );
        assert_eq!(
            h.append_committed(alice, msg_event(10, 102, 2)).await,
            EventSeq(2)
        );
        assert_eq!(
            h.append_committed(
                alice,
                NewUserEvent {
                    event_type: EventType::ConversationCreated,
                    conversation_id: Some(ConversationId(Uuid::from_u128(11))),
                    message_id: None,
                    sequence_number: None,
                    actor_id: None,
                }
            )
            .await,
            EventSeq(3)
        );
        assert_eq!(
            h.append_committed(bob, msg_event(10, 103, 2)).await,
            EventSeq(2)
        );

        let alice_page = h.service.page(alice, EventSeq(0), 10).await.unwrap();
        assert_eq!(alice_page.head, EventSeq(3));
        assert!(alice_page.caught_up);
        assert_eq!(
            alice_page
                .events
                .iter()
                .map(|e| (e.event_seq, e.event_type))
                .collect::<Vec<_>>(),
            vec![
                (EventSeq(1), EventType::MessageNew),
                (EventSeq(2), EventType::MessageNew),
                (EventSeq(3), EventType::ConversationCreated),
            ]
        );

        let bob_page = h.service.page(bob, EventSeq(0), 10).await.unwrap();
        assert_eq!(bob_page.head, EventSeq(2));
        assert!(bob_page.caught_up);
        assert_eq!(bob_page.events.len(), 2);
    }

    #[tokio::test]
    async fn page_boundaries_and_caught_up_flag() {
        let h = Harness::new();
        let alice = uid(1);

        // Empty log for brand-new user is caught up at head 0.
        let empty = h.service.page(alice, EventSeq(0), 50).await.unwrap();
        assert!(empty.events.is_empty());
        assert_eq!(empty.head, EventSeq(0));
        assert!(empty.caught_up);

        for i in 1..=5 {
            h.append_committed(alice, msg_event(1, i, i as u64)).await;
        }

        // Page 1: seq 1..=2, caught_up = false.
        let p1 = h.service.page(alice, EventSeq(0), 2).await.unwrap();
        assert_eq!(p1.head, EventSeq(5));
        assert!(!p1.caught_up);
        assert_eq!(
            p1.events.iter().map(|e| e.event_seq).collect::<Vec<_>>(),
            vec![EventSeq(1), EventSeq(2)]
        );

        // Page 2: seq 3..=4, caught_up = false.
        let p2 = h.service.page(alice, EventSeq(2), 2).await.unwrap();
        assert_eq!(p2.head, EventSeq(5));
        assert!(!p2.caught_up);
        assert_eq!(
            p2.events.iter().map(|e| e.event_seq).collect::<Vec<_>>(),
            vec![EventSeq(3), EventSeq(4)]
        );

        // Page 3: seq 5, caught_up = true.
        let p3 = h.service.page(alice, EventSeq(4), 2).await.unwrap();
        assert_eq!(p3.head, EventSeq(5));
        assert!(p3.caught_up);
        assert_eq!(
            p3.events.iter().map(|e| e.event_seq).collect::<Vec<_>>(),
            vec![EventSeq(5)]
        );

        // Cursor already at head: empty, caught_up = true.
        let at_head = h.service.page(alice, EventSeq(5), 2).await.unwrap();
        assert!(at_head.events.is_empty());
        assert_eq!(at_head.head, EventSeq(5));
        assert!(at_head.caught_up);

        // Cursor ahead of head requires a reset.
        assert_eq!(
            h.service.page(alice, EventSeq(9), 2).await.unwrap_err(),
            SyncError::ResetRequired { head: EventSeq(5) }
        );
    }

    #[tokio::test]
    async fn page_clamps_limit_to_max_100_and_min_1() {
        let h = Harness::new();
        let alice = uid(1);
        for i in 1..=105 {
            h.append_committed(alice, msg_event(1, i, i as u64)).await;
        }

        let capped = h.service.page(alice, EventSeq(0), 500).await.unwrap();
        assert_eq!(capped.events.len(), MAX_PAGE_LIMIT);
        assert_eq!(capped.events.last().unwrap().event_seq, EventSeq(100));
        assert_eq!(capped.head, EventSeq(105));
        assert!(!capped.caught_up);

        let zero_clamped = h.service.page(alice, EventSeq(100), 0).await.unwrap();
        assert_eq!(zero_clamped.events.len(), 1);
        assert_eq!(zero_clamped.events[0].event_seq, EventSeq(101));
        assert!(!zero_clamped.caught_up);
    }

    #[tokio::test]
    async fn reset_threshold_triggers_above_1000_and_allows_exact_boundary() {
        let h = Harness::new();
        let alice = uid(1);
        for i in 1..=1_005 {
            h.append_committed(alice, msg_event(1, i, i as u64)).await;
        }

        // Lag = 1005 - 4 = 1001 > 1000 -> ResetRequired.
        let err = h.service.page(alice, EventSeq(4), 100).await.unwrap_err();
        assert_eq!(
            err,
            SyncError::ResetRequired {
                head: EventSeq(1_005)
            }
        );
        // Dropped transaction rolled back cleanly.
        assert_eq!(h.state.lock().unwrap().rolled_back_count, 1);

        // Lag = 1005 - 5 = 1000 == RESET_THRESHOLD -> allowed.
        let ok = h.service.page(alice, EventSeq(5), 100).await.unwrap();
        assert_eq!(ok.events.len(), 100);
        assert_eq!(ok.events[0].event_seq, EventSeq(6));
        assert!(!ok.caught_up);
    }

    #[tokio::test]
    async fn append_propagates_storage_errors() {
        let h = Harness::new();
        let alice = uid(1);

        h.state.lock().unwrap().fail_next_seq = true;
        let mut tx = h.uow.begin().await.unwrap();
        assert_eq!(
            h.service.append(&mut tx, alice, msg_event(1, 1, 1)).await,
            Err(SyncError::Storage(StorageError))
        );
        drop(tx);

        h.state.lock().unwrap().fail_next_seq = false;
        h.state.lock().unwrap().fail_insert = true;
        let mut tx = h.uow.begin().await.unwrap();
        assert_eq!(
            h.service.append(&mut tx, alice, msg_event(1, 1, 1)).await,
            Err(SyncError::Storage(StorageError))
        );
    }

    #[tokio::test]
    async fn unrepresentable_event_resets_to_the_head_without_the_good_events_before_it() {
        for bad in [UNKNOWN, NO_CONVERSATION] {
            let h = Harness::new();
            h.append_all(uid(1), &[GOOD, GOOD, bad, GOOD]).await;
            assert_eq!(
                h.page_error(uid(1), 0).await,
                SyncError::ResetRequired { head: EventSeq(4) }
            );
            assert_eq!(h.reads(), (2, 1));

            // Paging on from the reset head goes past the bad event.
            let page = h.service.page(uid(1), EventSeq(4), 100).await.unwrap();
            assert!(page.events.is_empty() && page.caught_up);
        }

        // The bad event can be the newest one.
        let h = Harness::new();
        h.append_all(uid(1), &[GOOD, UNKNOWN]).await;
        assert_eq!(
            h.page_error(uid(1), 1).await,
            SyncError::ResetRequired { head: EventSeq(2) }
        );
    }

    #[tokio::test]
    async fn reset_past_an_unrepresentable_event_uses_the_head_read_after_detection() {
        let h = Harness::new();
        h.append_all(uid(1), &[GOOD, UNKNOWN]).await;
        h.state.lock().unwrap().after_page_read = Some(Box::new(|state| {
            state.counters.insert(uid(1), 7);
        }));
        assert_eq!(
            h.page_error(uid(1), 0).await,
            SyncError::ResetRequired { head: EventSeq(7) }
        );
        assert_eq!(h.reads(), (2, 1));
    }

    #[tokio::test]
    async fn counter_behind_an_unrepresentable_event_is_an_error_and_not_a_reset() {
        if crate::telemetry::passed_in_own_process(
            module_path!(),
            "counter_behind_an_unrepresentable_event_is_an_error_and_not_a_reset",
        ) {
            return;
        }
        let (logs, _guard) = crate::telemetry::capture_logs();
        // Lower than the bad event from the start.
        let h = Harness::new();
        h.append_all(uid(1), &[GOOD, GOOD, UNKNOWN]).await;
        h.state.lock().unwrap().counters.insert(uid(1), 2);
        assert_eq!(h.page_error(uid(1), 0).await, SyncError::CounterBehindEvent);
        assert_decision_logs(&logs, &[("ERROR", 3, "counter_behind_event")]);

        // Gone when it is read again.
        let h = Harness::new();
        h.append_all(uid(1), &[GOOD, GOOD, UNKNOWN]).await;
        h.state.lock().unwrap().after_page_read = Some(Box::new(|state| {
            state.counters.remove(&uid(1));
        }));
        assert_eq!(h.page_error(uid(1), 0).await, SyncError::CounterBehindEvent);
    }

    #[tokio::test]
    async fn unrepresentable_event_only_affects_the_page_that_holds_it() {
        let h = Harness::new();
        h.append_all(uid(1), &[UNKNOWN, GOOD, GOOD, NO_CONVERSATION])
            .await;

        // Event 1 is below the cursor and event 4 is in a later page.
        let page = h.service.page(uid(1), EventSeq(1), 2).await.unwrap();
        assert_eq!(
            page.events.iter().map(|e| e.event_seq).collect::<Vec<_>>(),
            vec![EventSeq(2), EventSeq(3)]
        );
        assert_eq!(page.head, EventSeq(4));
        assert!(!page.caught_up);
        assert_eq!(
            h.page_error(uid(1), 3).await,
            SyncError::ResetRequired { head: EventSeq(4) }
        );
    }

    #[tokio::test]
    async fn lagging_cursor_resets_without_reading_a_page_that_holds_a_bad_event() {
        let h = Harness::new();
        h.append_all(uid(1), &[UNKNOWN]).await;
        h.state.lock().unwrap().counters.insert(uid(1), 1_001);
        assert_eq!(
            h.page_error(uid(1), 0).await,
            SyncError::ResetRequired {
                head: EventSeq(1_001)
            }
        );
        assert_eq!(h.reads(), (1, 0));
    }

    #[tokio::test]
    async fn reset_past_unrepresentable_events_logs_the_first_one_once() {
        if crate::telemetry::passed_in_own_process(
            module_path!(),
            "reset_past_unrepresentable_events_logs_the_first_one_once",
        ) {
            return;
        }
        let h = Harness::new();
        h.append_all(uid(1), &[GOOD, NO_CONVERSATION, UNKNOWN])
            .await;
        let (logs, _guard) = crate::telemetry::capture_logs();
        assert_eq!(
            h.page_error(uid(1), 0).await,
            SyncError::ResetRequired { head: EventSeq(3) }
        );
        assert_decision_logs(&logs, &[("WARN", 2, "missing_conversation_id")]);
    }

    /// The captured lines must be exactly these decisions about `uid(1)`, with no other field.
    fn assert_decision_logs(logs: &Mutex<Vec<u8>>, expected: &[(&str, u64, &str)]) {
        let captured = String::from_utf8(logs.lock().unwrap().clone()).unwrap();
        let lines: Vec<serde_json::Value> = captured
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        assert_eq!(lines.len(), expected.len(), "{captured}");
        for (line, (level, event_seq, reason)) in lines.iter().zip(expected) {
            assert_eq!(line["level"], *level);
            let mut fields = line["fields"].as_object().unwrap().clone();
            assert!(fields.remove("message").is_some());
            assert_eq!(
                serde_json::Value::Object(fields),
                serde_json::json!({
                    "user_id": uid(1).to_string(),
                    "event_seq": event_seq,
                    "reason": reason,
                })
            );
        }
    }

    #[tokio::test]
    async fn storage_failures_around_an_unrepresentable_event_stay_storage_errors() {
        let h = Harness::new();
        h.append_all(uid(1), &[GOOD, UNKNOWN]).await;
        h.state.lock().unwrap().fail_page_read = true;
        assert_eq!(
            h.page_error(uid(1), 0).await,
            SyncError::Storage(StorageError)
        );
        assert_eq!(h.reads(), (1, 1));

        h.state.lock().unwrap().fail_page_read = false;
        h.state.lock().unwrap().fail_head_read = Some(2);
        assert_eq!(
            h.page_error(uid(1), 0).await,
            SyncError::Storage(StorageError)
        );
        assert_eq!(h.reads(), (2, 1));
    }
}
