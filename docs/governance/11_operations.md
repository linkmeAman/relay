# Operations Rules

**Scope:** Operational observability, health, deployment, recovery, retention, runbooks, and capacity for the Relay MVP. Security redaction follows SEC-001 in `09_security_privacy.md`; release evidence follows `12_release_gates.md`.

## Observability

### OPS-001 — Connection and resource metrics
- **Level:** MUST
- **Rule:** The service MUST measure active WebSocket connections, memory per connection, and CPU.
- **Why:** Tracks load and per-connection resource cost.
- **Source:** doc 03 §9
- **Enforced by:** review:Does the evidence show that The service MUST measure active WebSocket connections, memory per connection, and CPU?
- **Gate:** G4

### OPS-002 — Message latency metrics
- **Level:** MUST
- **Rule:** The service MUST measure message accept latency at p50, p95, and p99 and fan-out latency.
- **Why:** Makes acceptance and delivery latency visible.
- **Source:** doc 03 §9
- **Enforced by:** review:Does the evidence show that The service MUST measure message accept latency at p50, p95, and p99 and fan-out latency?
- **Gate:** G4

### OPS-003 — Database metrics
- **Level:** MUST
- **Rule:** The service MUST measure database query latency and pool saturation.
- **Why:** Reveals database bottlenecks.
- **Source:** doc 03 §9
- **Enforced by:** review:Does the evidence show that The service MUST measure database query latency and pool saturation?
- **Gate:** G4

### OPS-004 — Outbox metrics
- **Level:** MUST
- **Rule:** The service MUST measure outbox lag and attempts and dead-letter count.
- **Why:** Exposes delayed or failed outbox work.
- **Source:** doc 03 §9
- **Enforced by:** review:Does the evidence show that The service MUST measure outbox lag and attempts and dead-letter count?
- **Gate:** G3

### OPS-005 — Redis and queue metrics
- **Level:** MUST
- **Rule:** The service MUST measure Redis latency, queue depth, and slow-consumer count.
- **Why:** Reveals degraded Redis and consumer backpressure.
- **Source:** doc 03 §9
- **Enforced by:** review:Does the evidence show that The service MUST measure Redis latency, queue depth, and slow-consumer count?
- **Gate:** G4

### OPS-006 — Recovery and security metrics
- **Level:** MUST
- **Rule:** The service MUST measure reconnect rate, sync catch-up duration, rate-limit rejections, and auth failures.
- **Why:** Makes recovery load and rejected requests visible.
- **Source:** doc 03 §9
- **Enforced by:** review:Does the evidence show that The service MUST measure reconnect rate, sync catch-up duration, rate-limit rejections, and auth failures?
- **Gate:** G4

### OPS-007 — Mobile metrics
- **Level:** MUST
- **Rule:** The mobile app MUST measure startup, battery, and memory.
- **Why:** Makes mobile resource regressions measurable.
- **Source:** doc 03 §9
- **Enforced by:** review:Does the evidence show that The mobile app MUST measure startup, battery, and memory?
- **Gate:** G7

### OPS-008 — Structured tracing
- **Level:** MUST
- **Rule:** Logs MUST use structured tracing with request, connection, and device IDs and sample high-volume events.
- **Why:** Correlates operations without logging every high-volume event.
- **Source:** doc 03 §9
- **Enforced by:** review:Does the evidence show that Logs MUST use structured tracing with request, connection, and device IDs and sample high-volume events?
- **Gate:** G4

Observability redaction follows SEC-001 in `09_security_privacy.md`.

### OPS-009 — Dashboards
- **Level:** MUST
- **Rule:** Operational dashboards MUST reside in `infrastructure/monitoring/`.
- **Why:** Keeps dashboards with operational infrastructure.
- **Source:** doc 04 §1; doc 01 §4
- **Enforced by:** review:Does the evidence show that Operational dashboards MUST reside in `infrastructure/monitoring/`?
- **Gate:** G7

### OPS-010 — Outbox alerts
- **Level:** MUST
- **Rule:** Alerts MUST fire when outbox lag exceeds 30 seconds or dead-letter count exceeds zero.
- **Why:** Surfaces delayed and failed outbox work.
- **Source:** doc 03 §9
- **Enforced by:** review:Does the evidence show that Alerts MUST fire when outbox lag exceeds 30 seconds or dead-letter count exceeds zero?
- **Gate:** G4

### OPS-011 — Database alerts
- **Level:** MUST
- **Rule:** Alerts MUST fire when database pool saturation exceeds 80 percent and on WAL archive lag.
- **Why:** Surfaces database saturation and backup risk.
- **Source:** doc 03 §9
- **Enforced by:** review:Does the evidence show that Alerts MUST fire when database pool saturation exceeds 80 percent and on WAL archive lag?
- **Gate:** G4

### OPS-012 — Service alerts
- **Level:** MUST
- **Rule:** Alerts MUST cover error-rate and p95-latency breaches and reconnect-rate spikes.
- **Why:** Surfaces service degradation and reconnect storms.
- **Source:** doc 03 §9
- **Enforced by:** review:Does the evidence show that Alerts MUST cover error-rate and p95-latency breaches and reconnect-rate spikes?
- **Gate:** G4

### OPS-013 — Mobile crash reporting
- **Level:** MUST
- **Rule:** Mobile crash reporting MUST be available and follow SEC-001 redaction.
- **Why:** Makes mobile crashes visible without exposing sensitive data.
- **Source:** doc 01 §4; doc 03 §6
- **Enforced by:** review:Does the evidence show that Mobile crash reporting MUST be available and follow SEC-001 redaction?
- **Gate:** G7

### OPS-014 — Document performance measurements
- **Level:** MUST
- **Rule:** Performance measurements MUST record the test environment and workload.
- **Why:** Makes performance results reproducible.
- **Source:** doc 03 §9
- **Enforced by:** review:Does the evidence show that Performance measurements MUST record the test environment and workload?
- **Gate:** G4

## Health and deployment

### OPS-015 — Liveness endpoint
- **Level:** MUST
- **Rule:** `/healthz` MUST report liveness without checking dependencies.
- **Why:** Keeps dependency outages from triggering liveness restarts.
- **Source:** doc 04 §3; GOV
- **Enforced by:** review:Does the evidence show that `/healthz` MUST report liveness without checking dependencies?
- **Gate:** G2

### OPS-016 — Readiness endpoint
- **Level:** MUST
- **Rule:** `/readyz` MUST check PostgreSQL only; Redis outage MUST report degraded status with a metric and alert without making readiness fail. Redis revocation recovery MUST obey ADR-054's bounded connection/command waits, jittered reconnect, batch pacing, pool-inclusive timeout and subscription/epoch limits (see `04_backend.md`, BE rules).
- **Why:** Keeps Redis outages from removing healthy servers from service.
- **Source:** doc 04 §3; ADR-049; GOV; ADR-054
- **Enforced by:** review:Does readiness depend only on PostgreSQL, with Redis degradation metric and alert, and does revocation recovery obey ADR-054 limits?
- **Gate:** G2

### OPS-017 — Metrics endpoint
- **Level:** MUST
- **Rule:** The server MUST expose operational metrics at `/metrics`.
- **Why:** Makes service metrics available to monitoring.
- **Source:** doc 04 §3
- **Enforced by:** review:Does the evidence show that The server MUST expose operational metrics at `/metrics`?
- **Gate:** G4

### OPS-018 — Drain connections
- **Level:** MUST
- **Rule:** On drain the server MUST mark readiness false before stopping acceptance and initiating connection closure, attempt `4010` when the sink remains usable, and await tracked WebSocket actor and socket-owner completion. Each socket MUST be dropped and registry/closing-set ownership removed within ADR-052's single 2-second deadline from the earliest close trigger or closing-set entry (normal scheduling latency excluded); delivery is best effort and a forced transport drop on expiry satisfies closure.
- **Why:** Allows clients to reconnect during rolling deployment.
- **Source:** doc 02 §6; ADR-052; GOV
- **Enforced by:** review:Does readiness become false before acceptance stops and closure starts, with best-effort 4010, the shared 2-second deadline and awaited actor/socket-owner completion?
- **Gate:** G2

### OPS-019 — Reproducible container builds
- **Level:** MUST
- **Rule:** Each release MUST use a reproducible container build.
- **Why:** Makes release artifacts repeatable.
- **Source:** doc 03 §10
- **Enforced by:** review:Does the evidence show that Each release MUST use a reproducible container build?
- **Gate:** G7

### OPS-020 — Staged deployment
- **Level:** MUST
- **Rule:** Each release MUST use staged deployment.
- **Why:** Limits the impact of a faulty release.
- **Source:** doc 03 §10
- **Enforced by:** review:Does the evidence show that Each release MUST use staged deployment?
- **Gate:** G7

### OPS-021 — Rollback plan
- **Level:** MUST
- **Rule:** Each release MUST have a rollback plan.
- **Why:** Makes recovery from a failed release actionable.
- **Source:** doc 03 §10
- **Enforced by:** review:Does the evidence show that Each release MUST have a rollback plan?
- **Gate:** G7

### OPS-022 — Deployment smoke tests
- **Level:** MUST
- **Rule:** Each deployment MUST run smoke tests after deployment.
- **Why:** Detects deployment failures promptly.
- **Source:** doc 03 §10
- **Enforced by:** review:Does the evidence show that Each deployment MUST run smoke tests after deployment?
- **Gate:** G7

Migration compatibility follows `04_backend.md` (BE rules).

### OPS-023 — Migration order
- **Level:** MUST
- **Rule:** Deployments MUST apply server migrations before deploying new code.
- **Why:** Ensures the new schema is available before new code starts.
- **Source:** GOV
- **Enforced by:** review:Does the evidence show that Deployments MUST apply server migrations before deploying new code?
- **Gate:** G2

### OPS-024 — Startup configuration
- **Level:** MUST
- **Rule:** Deployment configuration MUST come from environment variables and be validated at startup.
- **Why:** Rejects invalid configuration before serving traffic.
- **Source:** doc 03 §6; GOV
- **Enforced by:** review:Does the evidence show that Deployment configuration MUST come from environment variables and be validated at startup?
- **Gate:** G2

### OPS-025 — Deployment targets
- **Level:** MUST
- **Rule:** Deployment code MUST NOT hard-code hosts, paths, or users; it MUST use validated configuration and fail when a target is ambiguous.
- **Why:** Prevents deployment to an unintended target.
- **Source:** GOV
- **Enforced by:** review:Does the evidence show that Deployment code MUST NOT hard-code hosts, paths, or users, it MUST use validated configuration and fail when a target is ambiguous?
- **Gate:** G2

### OPS-026 — Local infrastructure
- **Level:** MUST
- **Rule:** Docker Compose MUST be used for local infrastructure only.
- **Why:** Keeps the local infrastructure tool within its documented scope.
- **Source:** doc 03 §1
- **Enforced by:** review:Does the evidence show that Docker Compose MUST be used for local infrastructure only?
- **Gate:** G0

## Data protection and lifecycle

### OPS-027 — Database backups
- **Level:** MUST
- **Rule:** Backups MUST use continuous WAL archiving and periodic base backups.
- **Why:** Provides a recoverable database history.
- **Source:** doc 01 §8; ADR-020
- **Enforced by:** review:Does the evidence show that Backups MUST use continuous WAL archiving and periodic base backups?
- **Gate:** G7

### OPS-028 — Recovery targets
- **Level:** MUST
- **Rule:** The backup and recovery process MUST meet RPO 5 minutes and RTO 1 hour.
- **Why:** Bounds acceptable loss and recovery time.
- **Source:** ADR-020
- **Enforced by:** review:Does the evidence show that The backup and recovery process MUST meet RPO 5 minutes and RTO 1 hour?
- **Gate:** G7

### OPS-029 — Backup protection
- **Level:** MUST
- **Rule:** Backups MUST be encrypted and stored off the primary host.
- **Why:** Protects backups from disclosure and host loss.
- **Source:** ADR-020
- **Enforced by:** review:Does the evidence show that Backups MUST be encrypted and stored off the primary host?
- **Gate:** G7

### OPS-030 — Restore drills
- **Level:** MUST
- **Rule:** A restore drill MUST pass before release and recur at least quarterly with measured RTO.
- **Why:** Proves recovery works and remains practiced.
- **Source:** ADR-020; doc 03 §7
- **Enforced by:** review:Does the evidence show that A restore drill MUST pass before release and recur at least quarterly with measured RTO?
- **Gate:** G7

### OPS-031 — Retention schedule
- **Level:** MUST
- **Rule:** Retention and deletion jobs MUST enforce the schedule in the table below (`ADR-019` retained schedules plus `ADR-022` parked deletion resolving Open Question 2; GDPR/erasure review required before `G8`).
- **Why:** Applies consistent data lifetimes, retains `ADR-019` operational cleanup windows, and preserves parked messages for sender restore.
- **Source:** ADR-019; ADR-022; doc 03 §7
- **Enforced by:** review:Does the evidence show that retention and deletion jobs enforce the ADR-019 and ADR-022 schedule in the table below?
- **Gate:** G7

| Data | Retention |
|---|---|
| Messages | Until deleted (parked) by a participant or account deletion |
| Deleted messages | Parked (`parked_at` set, body kept server-side encrypted at rest, never auto-purged; sender-only restore; clients show `"Message deleted"`) |
| `user_events` | 30 days (retained from `ADR-019`) |
| Published outbox rows | 7 days (retained from `ADR-019`) |
| Final push attempts | 7 days after finalization (`ADR-059`); waiting and sending attempts are kept |
| Revoked/expired sessions | 30 days (retained from `ADR-019`) |
| Backups | 35 days (retained from `ADR-019`) |
| Account deletion | Credentials, sessions, devices, and push tokens removed; `users` row kept as tombstone (handle released, display `"Deleted user"`); sent messages parked (`G8` GDPR/erasure review) |

### OPS-032 — Retention job behavior
- **Level:** MUST
- **Rule:** Scheduled event pruning, outbox cleanup, and session cleanup jobs MUST be batched, idempotent, and observable with metrics; parked messages MUST NOT be auto-purged.
- **Why:** Makes cleanup safe to retry and monitor while preserving parked messages per `ADR-022`.
- **Source:** ADR-019; ADR-022; doc 03 §7
- **Enforced by:** review:Does the evidence show that scheduled event pruning, outbox cleanup, and session cleanup jobs are batched, idempotent, and observable with metrics, and never auto-purge parked messages?
- **Gate:** G7

### OPS-033 — Account deletion workflow
- **Level:** MUST
- **Rule:** Account deletion MUST remove credentials, revoke and remove sessions, delete devices and push tokens, keep the `users` row as a tombstone (releasing the handle and displaying `"Deleted user"`), and park the deleted user's sent messages rather than hard-deleting them within 30 days.
- **Why:** Revokes access and removes credentials immediately while preserving counterpart history under `ADR-022` parked deletion.
- **Source:** ADR-019; ADR-022; doc 03 §7
- **Enforced by:** review:Does the evidence show that account deletion removes credentials, sessions, devices, and push tokens, tombstones the users row as "Deleted user", and parks sent messages?
- **Gate:** G7

## Runbooks and capacity

### OPS-034 — Database recovery runbook
- **Level:** MUST
- **Rule:** A database failover and restore runbook MUST exist in `docs/runbooks/` with trigger, diagnosis, action, and verification.
- **Why:** Provides a repeatable database recovery response.
- **Source:** doc 01 §8; GOV
- **Enforced by:** review:Does the evidence show that A database failover and restore runbook MUST exist in `docs/runbooks/` with trigger, diagnosis, action, and verification?
- **Gate:** G7

### OPS-035 — Outbox backlog runbook
- **Level:** MUST
- **Rule:** An outbox backlog runbook MUST exist in `docs/runbooks/` with trigger, diagnosis, action, and verification.
- **Why:** Provides a repeatable backlog response.
- **Source:** doc 01 §8; GOV
- **Enforced by:** review:Does the evidence show that An outbox backlog runbook MUST exist in `docs/runbooks/` with trigger, diagnosis, action, and verification?
- **Gate:** G7

### OPS-036 — Redis outage runbook
- **Level:** MUST
- **Rule:** A Redis outage runbook MUST exist in `docs/runbooks/` with trigger, diagnosis, action, and verification, reflecting ADR-054's recovery and fail-closed timing and ADR-055's client/image and deployment TLS requirements.
- **Why:** Provides a repeatable Redis outage response.
- **Source:** doc 01 §8; GOV; ADR-054; ADR-055
- **Enforced by:** review:Does docs/runbooks/redis-outage.md cover trigger, diagnosis, action and verification under ADR-054/055, with implementation and drill gaps explicit?
- **Gate:** G7

### OPS-037 — Reconnect storm runbook
- **Level:** MUST
- **Rule:** A mass reconnect storm runbook MUST exist in `docs/runbooks/` with trigger, diagnosis, action, and verification.
- **Why:** Provides a repeatable reconnect storm response.
- **Source:** doc 01 §8; GOV
- **Enforced by:** review:Does the evidence show that A mass reconnect storm runbook MUST exist in `docs/runbooks/` with trigger, diagnosis, action, and verification?
- **Gate:** G7

### OPS-038 — Signing key rotation runbook
- **Level:** MUST
- **Rule:** A token signing key rotation runbook MUST exist in `docs/runbooks/` with trigger, diagnosis, action, and verification.
- **Why:** Provides a repeatable signing key rotation response.
- **Source:** doc 01 §8; doc 03 §6; GOV
- **Enforced by:** review:Does the evidence show that A token signing key rotation runbook MUST exist in `docs/runbooks/` with trigger, diagnosis, action, and verification?
- **Gate:** G7

### OPS-039 — Scale the monolith first
- **Level:** MUST
- **Rule:** The backend MUST scale vertically and horizontally before extracting services.
- **Why:** Defers service extraction until simpler scaling is exhausted.
- **Source:** ADR-004
- **Enforced by:** review:Does the evidence show that The backend MUST scale vertically and horizontally before extracting services?
- **Gate:** G4

### OPS-040 — Multiple instances
- **Level:** MUST
- **Rule:** A deployment with a second backend instance MUST use the Redis implementation of `WakeBus`.
- **Why:** Delivers cross-instance wake-ups.
- **Source:** ADR-009
- **Enforced by:** review:Does the evidence show that A deployment with a second backend instance MUST use the Redis implementation of `WakeBus`?
- **Gate:** G4

### OPS-041 — Connection capacity
- **Level:** MUST
- **Rule:** Expansion to 10,000 or more concurrent connections MUST follow profiling and capacity testing.
- **Why:** Requires evidence before increasing connection capacity.
- **Source:** doc 01 §7
- **Enforced by:** review:Does the evidence show that Expansion to 10,000 or more concurrent connections MUST follow profiling and capacity testing?
- **Gate:** G4

## New decisions introduced by this file

- OPS-015: Dependency-free liveness avoids unnecessary restarts.
- OPS-016: PostgreSQL-only readiness preserves service during Redis degradation.
- OPS-018: Readiness changes before connections close during draining.
- OPS-023: Migration ordering prepares the schema for new code.
- OPS-024: Environment configuration makes deployments configurable and startup validation explicit.
- OPS-025: Validated targets prevent ambiguous deployments.
- OPS-034: Required runbook sections make recovery actionable.
- OPS-035: Required runbook sections make backlog response actionable.
- OPS-036: Required runbook sections make outage response actionable.
- OPS-037: Required runbook sections make storm response actionable.
- OPS-038: Required runbook sections make key rotation actionable.
