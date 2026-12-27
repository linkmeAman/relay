use super::OutboxError;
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

/// Why a push job was settled without an attempt (ADR-059); the names are metric label values.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum HandoverSkipReason {
    NotConfigured,
    BeforeStart,
    NotAMessage,
    EventMissing,
    NoDevice,
}

impl HandoverSkipReason {
    pub const ALL: [Self; 5] = [
        Self::NotConfigured,
        Self::BeforeStart,
        Self::NotAMessage,
        Self::EventMissing,
        Self::NoDevice,
    ];
}

/// A claimed push job. `attempts` is the stored value: a failure is recorded only while it holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClaimedPush {
    pub id: i64,
    pub attempts: i32,
}

/// A result of one push handover that leaves nothing to record.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HandoverOutcome {
    /// No push job is due.
    Empty,
    /// The job is settled and has no attempt.
    WithoutAttempt(HandoverSkipReason),
    /// The commit was not confirmed, yet the job is published: by this commit or by another worker
    /// after its rollback. Nobody can tell, so it is not counted.
    Uncertain,
}

/// A handover that left no trace. `claimed` is the job whose failure must be recorded; it is
/// `None` if the job is not to blame, which then stays due with its attempts unspent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HandoverFailure {
    pub error: OutboxError,
    pub claimed: Option<ClaimedPush>,
}
