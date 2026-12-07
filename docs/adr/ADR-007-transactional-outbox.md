# ADR-007: Transactional outbox

- **Status:** Accepted
- **Date:** 2026-12-07
- **Deciders:** project owner (G0 sign-off)

## Context

Prevents the commit and the notification from becoming an unsafe dual write. Multiple publisher workers can run safely.

## Decision

Insert outbox rows in the same transaction as the message and user events. A publisher claims batches with `SELECT ... FOR UPDATE SKIP LOCKED`, publishes wake-ups and push jobs, then marks rows published.

**Properties:**
- Outbox payloads are small pointers (user id, event head), not message bodies.
- Ordering across workers is not guaranteed and is not required, because consumers read data by cursor.
- Retries use backoff; a row exceeding the retry limit goes to a dead-letter state with an alert.

## Consequences

Requires worker, retry policy, lag monitoring, and cleanup (published rows deleted after 7 days).

## Alternatives considered

Not recorded in source.

## Revisit when

Not specified in source.

## Related rules

- `02_architecture.md`
- `04_backend.md`
- `10_testing_quality.md`
- `12_release_gates.md`
