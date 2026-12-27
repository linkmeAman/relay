//! Transactional notification pointers and bounded wake hints (ADR-007, ADR-009, ARC-035).
mod error;
mod model;
mod ports;

pub use error::OutboxError;
pub use model::{
    ClaimedPush, ClaimedRow, HandoverFailure, HandoverOutcome, HandoverSkipReason, MAX_ATTEMPTS,
    OutboxRow, PUBLISHED_RETENTION, Topic, WakePayload, backoff,
};
pub use ports::{OutboxStore, OutboxWriter, PushHandoverStore, RemovalOutbox, WakeBus};

use relay_domain::{EventSeq, UserId};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};
use tokio::sync::watch;

/// Each receiver retains only the highest head; durable events remain in PostgreSQL.
#[derive(Clone, Default)]
pub struct InProcessWakeBus {
    users: Arc<Mutex<Subscribers>>,
}

type Subscribers = HashMap<UserId, watch::Sender<Option<EventSeq>>>;

impl WakeBus for InProcessWakeBus {
    async fn publish(&self, user_id: UserId, event_head: EventSeq) -> Result<(), OutboxError> {
        let mut users = self
            .users
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(sender) = users.get(&user_id) {
            if sender.receiver_count() == 0 {
                users.remove(&user_id);
            } else {
                // Hints can arrive out of order (`BE-018`): an older one must not hide a newer head,
                // but it still notifies because it may be what restarts a failed catch-up.
                sender.send_modify(|head| *head = (*head).max(Some(event_head)));
            }
        }
        Ok(())
    }

    async fn subscribe(
        &self,
        user_id: UserId,
    ) -> Result<watch::Receiver<Option<EventSeq>>, OutboxError> {
        let mut users = self
            .users
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        users.retain(|_, sender| sender.receiver_count() > 0);
        Ok(users
            .entry(user_id)
            .or_insert_with(|| watch::channel(None).0)
            .subscribe())
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use relay_domain::{EventSeq, UserId};

    #[test]
    fn backoff_curve_caps_without_overflow() {
        for (attempts, seconds) in [
            (0, 1),
            (1, 2),
            (8, 256),
            (9, 300),
            (10, 300),
            (u32::MAX, 300),
        ] {
            assert_eq!(backoff(attempts).whole_seconds(), seconds);
        }
        assert_eq!(MAX_ATTEMPTS, 10);
        assert_eq!(PUBLISHED_RETENTION.whole_days(), 7);
    }

    #[test]
    fn payload_is_only_an_event_pointer() {
        let payload = WakePayload {
            event_head: EventSeq(42),
        };
        let json = serde_json::to_value(payload).unwrap();
        assert_eq!(json, serde_json::json!({"event_head": 42}));
        assert_eq!(
            serde_json::from_value::<WakePayload>(json).unwrap(),
            payload
        );
        assert!(
            serde_json::from_value::<WakePayload>(serde_json::json!({
                "event_head": 42, "body": "not a pointer"
            }))
            .is_err()
        );
        assert_eq!(serde_json::to_string(&Topic::Wake).unwrap(), "\"wake\"");
        assert_eq!(serde_json::to_string(&Topic::Push).unwrap(), "\"push\"");
    }

    #[tokio::test]
    async fn wake_bus_coalesces_wakes_and_isolates_users() {
        let bus = InProcessWakeBus::default();
        let alice = UserId("00000000-0000-0000-0000-000000000001".parse().unwrap());
        let bob = UserId("00000000-0000-0000-0000-000000000002".parse().unwrap());
        let mut first = bus.subscribe(alice).await.unwrap();
        let mut second = bus.clone().subscribe(alice).await.unwrap();
        let mut other = bus.subscribe(bob).await.unwrap();
        assert_eq!(*first.borrow(), None);
        bus.publish(alice, EventSeq(1)).await.unwrap();
        bus.publish(alice, EventSeq(2)).await.unwrap();
        assert!(first.has_changed().unwrap());
        assert_eq!(*first.borrow_and_update(), Some(EventSeq(2)));
        assert_eq!(*second.borrow_and_update(), Some(EventSeq(2)));
        assert!(!first.has_changed().unwrap());
        assert!(!other.has_changed().unwrap());
        bus.publish(bob, EventSeq(3)).await.unwrap();
        assert_eq!(*other.borrow_and_update(), Some(EventSeq(3)));
        assert!(!first.has_changed().unwrap());
        drop(first);
        drop(second);
        bus.publish(alice, EventSeq(4)).await.unwrap();
        assert_eq!(*bus.subscribe(alice).await.unwrap().borrow(), None);
    }

    #[tokio::test]
    async fn wake_bus_keeps_the_highest_head_and_always_notifies() {
        tokio::time::timeout(std::time::Duration::from_secs(2), async {
            let bus = InProcessWakeBus::default();
            let user = UserId("00000000-0000-0000-0000-000000000001".parse().unwrap());
            let mut rx = bus.subscribe(user).await.unwrap();
            bus.publish(user, EventSeq(2)).await.unwrap();
            bus.publish(user, EventSeq(1)).await.unwrap();
            assert_eq!(*rx.borrow_and_update(), Some(EventSeq(2)));
            for older_or_equal in [1, 2] {
                bus.publish(user, EventSeq(older_or_equal)).await.unwrap();
                assert!(rx.has_changed().unwrap());
                assert_eq!(*rx.borrow_and_update(), Some(EventSeq(2)));
            }
            bus.publish(user, EventSeq(3)).await.unwrap();
            assert_eq!(*rx.borrow_and_update(), Some(EventSeq(3)));
        })
        .await
        .unwrap();
    }
}

pub mod publisher;
pub mod push_handover;

pub use ports::RemainingOutbox;
