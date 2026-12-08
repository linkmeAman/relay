use relay_domain::{EventSeq, UserId};
use serde::{Deserialize, Serialize};
use time::Duration;

// Tunable policy: docs/design/g3-send-path.md §7 and §12; tune before G3.
pub const MAX_ATTEMPTS: u32 = 10;
pub const PUBLISHED_RETENTION: Duration = Duration::days(7);

pub fn backoff(attempts: u32) -> Duration {
    Duration::seconds(2_i64.saturating_pow(attempts).min(300))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Topic {
    Wake,
    Push,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WakePayload {
    pub event_head: EventSeq,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OutboxRow {
    pub topic: Topic,
    pub user_id: UserId,
    pub payload: WakePayload,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClaimedRow {
    pub id: i64,
    pub topic: Topic,
    pub user_id: UserId,
    pub payload: WakePayload,
    pub attempts: u32,
}
