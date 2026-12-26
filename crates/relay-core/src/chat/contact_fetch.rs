use relay_domain::ConversationId;
use relay_network::ws::Reconnector;
use std::{
    collections::{HashSet, hash_map::RandomState},
    hash::BuildHasher,
};
use tokio::time::Instant;

pub(super) enum Outcome {
    Success,
    Failure,
    Defer,
    Unauthorized,
}

pub(super) struct ContactFetch {
    pub in_flight: Option<(ConversationId, i64)>,
    pub after: Option<ConversationId>,
    pub running: bool,
    again: bool,
    failed: HashSet<ConversationId>,
    pub retry: Option<Instant>,
    blocked: bool,
    renewed: bool,
    resume: Option<ConversationId>,
    boundary: Option<ConversationId>,
    wrapped: bool,
    backoff: Reconnector,
    random: RandomState,
    sample: u64,
}

impl Default for ContactFetch {
    fn default() -> Self {
        Self {
            in_flight: None,
            after: None,
            running: true,
            again: false,
            failed: HashSet::new(),
            retry: None,
            blocked: false,
            renewed: false,
            resume: None,
            boundary: None,
            wrapped: false,
            backoff: Reconnector::default(),
            random: RandomState::new(),
            sample: 0,
        }
    }
}

impl ContactFetch {
    pub fn signal(&mut self) {
        self.again = true;
    }
    pub fn start(&mut self) {
        if !self.running && self.again && !self.blocked {
            self.running = true;
            self.again = false;
            self.after = self.resume.take();
            self.boundary = self.after;
            self.wrapped = false;
        }
    }
    pub fn next_chat(&mut self, next: Option<(ConversationId, i64)>) {
        if next.is_none() && self.boundary.is_some() && !self.wrapped {
            self.after = None;
            self.wrapped = true;
            return;
        }
        let next =
            next.filter(|(id, _)| !self.wrapped || self.boundary.is_none_or(|end| id.0 <= end.0));
        if let Some((id, mark)) = next {
            self.after = Some(id);
            if !self.failed.contains(&id) {
                self.in_flight = Some((id, mark));
            }
        } else {
            self.running = false;
            if self.failed.is_empty() && !self.again {
                self.backoff.reset();
                self.retry = None;
            } else if !self.failed.is_empty() && self.retry.is_none() {
                self.delay();
            }
        }
    }
    fn delay(&mut self) {
        let delay = self.backoff.next_delay(|max| {
            self.sample = self.sample.wrapping_add(1);
            self.random.hash_one(self.sample) % (max + 1)
        });
        self.retry = Some(Instant::now() + delay);
    }
    pub fn outcome(&mut self, outcome: Outcome) {
        let Some((id, _)) = self.in_flight.take() else {
            return;
        };
        match outcome {
            Outcome::Success => {}
            Outcome::Failure => {
                self.failed.insert(id);
            }
            Outcome::Defer => {
                self.failed.insert(id);
                self.resume = Some(id);
                self.running = false;
                self.blocked = true;
                self.delay();
            }
            Outcome::Unauthorized => {
                self.running = false;
                self.blocked = !self.renewed;
                if self.renewed {
                    self.signal();
                } else {
                    self.failed.insert(id);
                }
                self.retry = None;
            }
        }
    }
    pub fn retry_due(&mut self) {
        self.retry = None;
        self.blocked = false;
        self.failed.clear();
        self.signal();
    }
    pub fn token_renewed(&mut self) {
        self.renewed = true;
        if self.retry.is_none() {
            self.blocked = false;
            self.failed.clear();
        }
        self.signal();
    }
    pub fn request_started(&mut self) {
        self.renewed = false;
    }
    pub fn reset(&mut self) {
        *self = Self::default();
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    #[test]
    fn failed_chats_wait_while_new_marks_can_start_a_pass() {
        let id = "00000000-0000-0000-0000-000000000001".parse().unwrap();
        let next = "00000000-0000-0000-0000-000000000002".parse().unwrap();
        let mut fetch = ContactFetch::default();
        fetch.next_chat(Some((id, 1)));
        fetch.outcome(Outcome::Failure);
        fetch.next_chat(Some((next, 1)));
        assert_eq!(fetch.in_flight, Some((next, 1)));
        fetch.outcome(Outcome::Success);
        fetch.next_chat(None);
        assert!(fetch.retry.is_some());
        fetch.signal();
        fetch.start();
        fetch.next_chat(Some((id, 1)));
        assert!(fetch.in_flight.is_none());
        fetch.retry_due();
        fetch.next_chat(Some((id, 1)));
        assert_eq!(fetch.in_flight, Some((id, 1)));
    }

    #[tokio::test(start_paused = true)]
    async fn deferred_pass_ignores_signals_until_delay_and_reset_discards_request() {
        let id = "00000000-0000-0000-0000-000000000001".parse().unwrap();
        let next = "00000000-0000-0000-0000-000000000002".parse().unwrap();
        let mut fetch = ContactFetch::default();
        fetch.next_chat(Some((id, 1)));
        let now = Instant::now();
        let ceiling = fetch.backoff.ceiling();
        fetch.outcome(Outcome::Defer);
        assert!(!fetch.running);
        assert!(fetch.blocked);
        let retry = fetch.retry.unwrap();
        assert!(retry >= now && retry <= now + ceiling);
        assert!(fetch.in_flight.is_none());
        fetch.signal();
        fetch.start();
        assert!(!fetch.running);
        assert!(fetch.in_flight.is_none());
        fetch.retry_due();
        fetch.start();
        assert!(fetch.running);
        assert_eq!(fetch.after, Some(id));
        fetch.next_chat(Some((next, 1)));
        assert_eq!(fetch.in_flight, Some((next, 1)));
        fetch.outcome(Outcome::Success);
        fetch.next_chat(None);
        assert_eq!(fetch.after, None);
        fetch.next_chat(Some((id, 1)));
        assert_eq!(fetch.in_flight, Some((id, 1)));
        fetch.reset();
        assert!(fetch.in_flight.is_none());
        assert!(fetch.running);
    }

    #[test]
    fn rejected_token_waits_for_renewal() {
        let id = "00000000-0000-0000-0000-000000000001".parse().unwrap();
        let mut fetch = ContactFetch::default();
        fetch.next_chat(Some((id, 1)));
        fetch.outcome(Outcome::Unauthorized);
        fetch.signal();
        fetch.start();
        assert!(!fetch.running);
        fetch.token_renewed();
        fetch.start();
        fetch.next_chat(Some((id, 1)));
        assert_eq!(fetch.in_flight, Some((id, 1)));
    }
    #[test]
    fn consecutive_failed_passes_grow_backoff_and_success_resets_it() {
        let id = "00000000-0000-0000-0000-000000000001".parse().unwrap();
        let mut fetch = ContactFetch::default();
        let initial = fetch.backoff.ceiling();
        fetch.next_chat(Some((id, 1)));
        fetch.outcome(Outcome::Failure);
        fetch.next_chat(None);
        assert_eq!(fetch.backoff.attempt(), 1);
        assert!(fetch.backoff.ceiling() > initial);
        fetch.retry_due();
        fetch.start();
        fetch.next_chat(Some((id, 1)));
        fetch.outcome(Outcome::Failure);
        fetch.next_chat(None);
        assert_eq!(fetch.backoff.attempt(), 2);
        fetch.retry_due();
        fetch.start();
        fetch.next_chat(Some((id, 1)));
        fetch.outcome(Outcome::Success);
        fetch.next_chat(None);
        assert_eq!(fetch.backoff.attempt(), 0);
        assert_eq!(fetch.backoff.ceiling(), initial);
        assert!(fetch.retry.is_none());
    }
    #[test]
    fn a_signal_during_a_pass_starts_one_fresh_pass() {
        let id = "00000000-0000-0000-0000-000000000001".parse().unwrap();
        let mut fetch = ContactFetch::default();
        fetch.next_chat(Some((id, 1)));
        fetch.signal();
        fetch.signal();
        fetch.outcome(Outcome::Success);
        fetch.next_chat(None);
        fetch.start();
        assert!(fetch.running);
        assert_eq!(fetch.after, None);
        fetch.next_chat(Some((id, 2)));
        fetch.outcome(Outcome::Success);
        fetch.next_chat(None);
        fetch.start();
        assert!(!fetch.running);
    }

    #[test]
    fn renewal_during_request_retries_old_token_but_not_new_token() {
        let id = "00000000-0000-0000-0000-000000000001".parse().unwrap();
        let mut fetch = ContactFetch::default();
        fetch.next_chat(Some((id, 1)));
        fetch.request_started();
        fetch.token_renewed();
        fetch.outcome(Outcome::Unauthorized);
        fetch.start();
        assert!(fetch.running);
        fetch.next_chat(Some((id, 1)));
        fetch.request_started();
        fetch.outcome(Outcome::Unauthorized);
        fetch.start();
        assert!(!fetch.running);
    }

    #[test]
    fn retry_during_another_request_does_not_reset_backoff() {
        let a = "00000000-0000-0000-0000-000000000001".parse().unwrap();
        let b = "00000000-0000-0000-0000-000000000002".parse().unwrap();
        let mut fetch = ContactFetch::default();
        fetch.next_chat(Some((a, 1)));
        fetch.outcome(Outcome::Failure);
        fetch.next_chat(None);
        assert_eq!(fetch.backoff.attempt(), 1);
        fetch.signal();
        fetch.start();
        fetch.next_chat(Some((b, 1)));
        fetch.retry_due();
        fetch.outcome(Outcome::Success);
        fetch.next_chat(None);
        assert_eq!(fetch.backoff.attempt(), 1);
        fetch.start();
        fetch.next_chat(Some((a, 1)));
        fetch.outcome(Outcome::Failure);
        fetch.next_chat(None);
        assert_eq!(fetch.backoff.attempt(), 2);
    }

    #[test]
    fn deferred_pass_resumes_and_wraps_once() {
        let a = "00000000-0000-0000-0000-000000000001".parse().unwrap();
        let b = "00000000-0000-0000-0000-000000000002".parse().unwrap();
        let c = "00000000-0000-0000-0000-000000000003".parse().unwrap();
        let mut fetch = ContactFetch::default();
        fetch.next_chat(Some((b, 1)));
        fetch.outcome(Outcome::Defer);
        fetch.retry_due();
        fetch.start();
        assert_eq!(fetch.after, Some(b));
        fetch.next_chat(Some((c, 1)));
        fetch.outcome(Outcome::Success);
        fetch.next_chat(None);
        assert_eq!(fetch.after, None);
        fetch.next_chat(Some((a, 1)));
        fetch.outcome(Outcome::Success);
        fetch.next_chat(Some((b, 1)));
        fetch.outcome(Outcome::Success);
        fetch.next_chat(Some((c, 1)));
        assert!(!fetch.running);
        fetch.reset();
        assert_eq!(fetch.after, None);
    }
}
