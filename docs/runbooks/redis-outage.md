# Redis outage and revocation recovery

Status: target procedure, not a validated drill. No application code uses Redis yet; the adapter, metrics/alert, real-Redis tests and operational evidence remain outstanding. This document supplies no gate sign-off.

Sources: Accepted [ADR-054](../adr/ADR-054-redis-revocation-timing-and-limits.md), [ADR-055](../adr/ADR-055-redis-client-and-test-image.md), [ADR-049](../adr/ADR-049-redis-for-ephemeral-state-with-interim-in-process-rate-limit-counters.md), [ADR-052](../adr/ADR-052-bounded-websocket-close.md); BE-031, SEC-001/011/012/023, OPS-016/036. PostgreSQL remains authoritative.

## Trigger

Redis connection/command failures or timeouts, or the Redis degraded metric/alert required by OPS-016. Redis failure alone must not fail `/readyz`; readiness checks PostgreSQL only.

## Diagnosis

- Check Redis reachability and connection/command outcomes using redacted diagnostics. Never log message bodies, tokens or keys (SEC-001).
- Check PostgreSQL availability and pool saturation separately: recovery and pre-expiry current checks include pool acquisition in their timeout.
- Check whether subscription reconciliation or retained zero-count users are delaying recovery. Redis presence and wake-ups are reconstructable hints, never evidence of message loss.

## Action

- Restore Redis reachability while retaining PostgreSQL as authority. Revocation uses `user:{id}` control; missed wake-ups are repaired from the durable event log by the existing safety-poll/reconnect design.
- Enforce ADR-054's 2-second connection and command timeouts (subscribe, unsubscribe and publish). Reconnect exponentially from 1 second, capped at 30 seconds, with full jitter within each cap.
- Space recovery batch starts by at least 1 second, with event-driven notification. Recover at most 100 sessions per batch with a 2-second total timeout including pool acquisition. Reconcile at most 100 subscribes and 100 unsubscribes per round. When more than 5,000 retained zero-count users wait, discard the Redis connection and start a new epoch.
- Retain the at-most-15-minute revocation fallback: start the PostgreSQL current check 3 seconds before token expiry with a 1-second total timeout including pool acquisition. On failure or timeout stop work and delivery, leaving two seconds for ADR-052 socket closure. The refresh grace cannot extend work/delivery after this failure. Notification stops matching work immediately, with best-effort `4002` when usable and forced transport drop/ownership cleanup within ADR-052's single deadline.
- Use ADR-055's server-only `redis = "=1.8.5"`, defaults disabled, `tokio-comp` only. Pin integration tests and local Compose to `docker.io/library/redis:7.4-alpine@sha256:7f7d30b7fdd09467bac58198a1f166dd69789d348d4fe859cccb20e0cf287fbe`; this pin is not yet applied. The selected client enables no TLS: decide and enable Redis TLS before deployment; plaintext is allowed only on loopback in local development and automated test harnesses.

## Verification (outstanding)

- Demonstrate cross-instance revocation and credential rejection with real Redis, including outage and recovery, stalled dial/commands, pool acquisition, pre-expiry failure/timeout and blocked socket cleanup. Assert ADR-054 limits and ADR-052's single closure deadline; writable sinks receive `4002`, while blocked sinks may be dropped without peer receipt.
- Demonstrate pacing, batch/subscription caps and the >5,000 zero-count-user epoch reset. For 5,000 sessions, fifty batches require at least 49 seconds between first and last starts, plus subscription and query completion time; do not interpret this lower bound as a recovery completion guarantee.
- Verify PostgreSQL-only readiness, Redis degraded metric/alert, recovery of ephemeral state and durable message catch-up. Record redacted results and CI/drill links in the gate inventory only after execution.
- Before the first Redis PR merges, supply ADR-055's binary size, ordered message handling while commands are pending, cancellation/shutdown, dependency/platform/current-advisory review and passing deny/audit evidence (see `13_workflow.md`, WF rules). These properties are not yet proven.

Stalls can disconnect valid sessions. Revisit ADR-054 when load tests show pool saturation, unacceptable recovery time or false disconnects, or token lifetime/ADR-052 deadline changes. Review client/image updates under ADR-055, including its Redis 7.4 RSALv2/SSPLv1 licence constraints.
