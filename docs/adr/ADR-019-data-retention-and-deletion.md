# ADR-019: Data retention and deletion

- **Status:** Superseded by ADR-022
- **Date:** 2026-12-07
- **Deciders:** project owner (G0 sign-off)

## Context

Not specified in source.

## Decision

**Decision (proposed, confirm with product/legal):**

| Data | Retention |
|---|---|
| Messages | Until deleted by a participant or account deletion |
| Deleted messages | Body cleared and tombstoned; purged after 30 days |
| `user_events` | 30 days |
| Published outbox rows | 7 days |
| Revoked/expired sessions | 30 days |
| Backups | 35 days |
| Account deletion | User data hard-deleted within 30 days; counterpart history shows "deleted user" (open question 2) |

Scheduled retention jobs are idempotent, batched, and observable.

## Consequences

Not specified in source.

## Alternatives considered

Not recorded in source.

## Revisit when

Not specified in source.

## Related rules

- `01_decision_governance.md`
- `04_backend.md`
- `08_ui_design_and_decisions.md`
- `09_security_privacy.md`
- `11_operations.md`
- `12_release_gates.md`
