//! Sync module application service: transactional append and cursor-based paging (ADR-015, BE-012..BE-015).

use relay_domain::{EventSeq, UserId};

use crate::modules::uow::UnitOfWork;

use super::{
    error::SyncError,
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
    /// Returns `SyncError::ResetRequired { head }` if the cursor is ahead or too far behind.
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
            self.repo.page_events(&mut tx, user, after, limit).await?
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

    #[derive(Default)]
    struct FakeState {
        counters: HashMap<UserId, u64>,
        events: HashMap<UserId, Vec<UserEvent>>,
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
            state.events.entry(user).or_default().push(UserEvent {
                user_id: user,
                event_seq: seq,
                event_type: event.event_type,
                conversation_id: event.conversation_id,
                message_id: event.message_id,
                sequence_number: event.sequence_number,
                actor_id: event.actor_id,
                created_at: self.now,
            });
            Ok(())
        }

        async fn page_events(
            &self,
            _tx: &mut FakeTx,
            user: UserId,
            after: EventSeq,
            limit: usize,
        ) -> Result<Vec<UserEvent>, SyncError> {
            let state = self.state.lock().unwrap();
            let Some(list) = state.events.get(&user) else {
                return Ok(Vec::new());
            };
            let mut out: Vec<UserEvent> = list
                .iter()
                .filter(|ev| ev.event_seq > after)
                .cloned()
                .collect();
            out.sort_by_key(|ev| ev.event_seq);
            out.truncate(limit);
            Ok(out)
        }

        async fn head(&self, _tx: &mut FakeTx, user: UserId) -> Result<EventSeq, SyncError> {
            let state = self.state.lock().unwrap();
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
    }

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
}
