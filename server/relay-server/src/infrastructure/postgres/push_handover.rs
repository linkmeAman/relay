//! PostgreSQL push handover: one job per transaction (ADR-059, BE-017, BE-018).
use crate::infrastructure::outbox::{
    ClaimedPush, HandoverFailure, HandoverOutcome, OutboxError, PushHandoverStore,
};
use sqlx::PgPool;
use time::OffsetDateTime;

pub struct PgPushHandoverStore {
    _pool: PgPool,
}

impl PgPushHandoverStore {
    pub fn new(pool: PgPool) -> Self {
        Self { _pool: pool }
    }
}

impl PushHandoverStore for PgPushHandoverStore {
    // Seam of the test commit: does nothing yet.
    async fn handover_one(&mut self) -> Result<HandoverOutcome, HandoverFailure> {
        Ok(HandoverOutcome::Empty)
    }

    async fn record_failure(
        &mut self,
        _: ClaimedPush,
        _: OffsetDateTime,
        _: bool,
    ) -> Result<bool, OutboxError> {
        Ok(false)
    }
}
