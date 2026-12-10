# ADR-034: `email_codes` Retention and Hourly Pruner

- **Status:** Accepted (owner, 2026-12-10)
- **Date:** 2026-12-10
- **Deciders:** project owner

## Context

`ADR-031` replaced `email_tokens` with `email_codes` for six-digit verification and password-reset codes. Every registration, verification resend, and password-reset request inserts a new row into `email_codes`. Code lifetimes are 30 minutes (`verify_email`) and 15 minutes (`reset_password`), and the per-user resend limiter (`RESEND_HOURLY_LIMIT`, `RESEND_INTERVAL`) inspects `email_codes.created_at` over a rolling 1-hour window.

Without retention cleanup, `email_codes` grows unboundedly, slowing scans and increasing backup size. Unlike `messages` (which are governed by `ADR-022` parked deletion) or `user_events` / `sessions` / `outbox_events` (`ADR-019`, `OPS-031`), `email_codes` holds short-lived one-time authentication artifacts whose utility ends once their lifetime and resend window have elapsed.

## Decision

1. **24-hour retention from `created_at`:**
   - Rows in `email_codes` with `created_at < now - 24 hours` are eligible for deletion, regardless of whether they were consumed (`used_at IS NOT NULL`) or left unused/expired.
   - A 24-hour window comfortably covers every code lifetime (15 min / 30 min) and the 1-hour rolling resend window (`RESEND_HOURLY_LIMIT = 5`), ensuring pruning never alters active verification, reset, or rate-limit state.
2. **Hourly background pruner:**
   - Add an `EmailCodePruner` task in `modules/auth`, spawned from `bootstrap.rs` alongside `OutboxPublisher` and governed by the shared `CancellationToken` for graceful shutdown (`BE-031`).
   - Run once immediately at startup and then hourly (every 3,600 seconds).
   - Log only deleted row counts and failure notices; never log codes, email addresses, or user identifiers (`SEC-001`).
3. **Bounded, idempotent batches:**
   - Delete in bounded batches of at most **1,000** rows per SQL statement (`DELETE FROM email_codes WHERE id IN (SELECT id FROM email_codes WHERE created_at < $1 LIMIT $2)`), looping until a batch deletes fewer than 1,000 rows (`BE-048`, `OPS-032`).
4. **Dedicated `created_at` index:**
   - Add forward-only migration `server/relay-server/migrations/0004_email_codes_retention.sql` creating `CREATE INDEX email_codes_created_idx ON email_codes (created_at);` (`BE-040`, `BE-041`).
   - The existing `(user_id, purpose, created_at DESC)` index serves per-user lookups and cannot efficiently drive a global `created_at < $1` retention scan.
5. **Legacy `email_tokens` out of scope:**
   - The legacy `email_tokens` table from `0001_identity.sql` is no longer written (`ADR-031`) and remains out of scope for this pruner; a later cleanup migration may drop it.

## Consequences

*(Maps from `doc 02 §4` Trade-offs.)*

- **Positive:**
  - Bounds `email_codes` table and index growth to roughly 24 hours of code traffic.
  - Bounded 1,000-row statements avoid long-running table locks and large vacuum spikes, and interrupted runs resume cleanly on the next cycle.
  - Preserves `RESEND_HOURLY_LIMIT` accuracy and active code lifetimes with a 23-hour safety margin.
- **Negative:**
  - Adds one B-tree index (`email_codes_created_idx`) maintained on inserts and deletes.
  - Retains expired codes for up to ~25 hours (24 h retention + up to 1 h between runs).

## Alternatives considered

- **Prune using `expires_at` or `used_at`:** Filtering on `used_at` or `expires_at` risks deleting rows still counted by `resend_window` (`created_at > now - 1 hour`) when a user burns or consumes a code immediately, breaking `RESEND_HOURLY_LIMIT`. Filtering on `created_at < now - 24 hours` uses a single monotonic column and protects both code lifetimes and resend accounting.
- **Unbounded single `DELETE FROM email_codes WHERE created_at < $1`:** Could hold locks and generate excessive WAL volume after an outage or backlog. Bounded 1,000-row batches match `PgOutboxStore::delete_published_batch` (`BE-048`, `OPS-032`).
- **Defer until G7 `RetentionJob` list (`SOL-010`):** `modules/retention` does not yet exist (`ADR-028`); waiting until G7 would leave `email_codes` unbounded in early deployments. Moving `EmailCodePruner` into a shared `RetentionJob` registry later is straightforward.

## Revisit when

- Gate `G7` introduces the unified `RetentionJob` scheduler (`SOL-010`) and retention metrics (`ADR-028`, `BE-049`, `OPS-032`); fold `EmailCodePruner` into that registry and add `relay_retention_runs_total` / `relay_retention_deleted_rows_total`.
- A cleanup migration drops the legacy `email_tokens` table (`ADR-031`).
- Code volume grows enough that hourly 1,000-row loops take excessive time (adjust interval or batch size, or partition by day).

## Related rules

- `docs/adr/ADR-031-email-codes-resend-and-me.md`, `docs/adr/ADR-019-data-retention-and-deletion.md`, `docs/adr/ADR-022-parked-deletion.md`
- `docs/governance/01_decision_governance.md` (`DEC-001`, `DEC-003`, `DEC-010`, `DEC-011`)
- `docs/governance/04_backend.md` (`BE-031`, `BE-035`, `BE-040`, `BE-041`, `BE-048`)
- `docs/governance/09_security_privacy.md` (`SEC-001`, `SEC-030`)
- `docs/governance/10_testing_quality.md` (`TST-004`, `TST-009`)
- `docs/governance/11_operations.md` (`OPS-031`, `OPS-032`)
