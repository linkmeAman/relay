# ADR-020: Backup and disaster recovery targets

- **Status:** Accepted
- **Date:** 2026-12-07
- **Deciders:** project owner (G0 sign-off)

## Context

Not specified in source.

## Decision

RPO 5 minutes via continuous WAL archiving; RTO 1 hour for the MVP. Backups are encrypted and stored off the primary host. A restore drill is mandatory before release and repeated at least quarterly.

## Consequences

Tight RPO needs reliable WAL archiving monitoring; relax targets only by explicit decision.

## Alternatives considered

Not recorded in source.

## Revisit when

Not specified in source.

## Related rules

- `01_decision_governance.md`
- `11_operations.md`
- `12_release_gates.md`
