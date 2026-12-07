# ADR-006: At-least-once transport with idempotent effects

- **Status:** Accepted
- **Date:** 2026-12-07
- **Deciders:** project owner (G0 sign-off)

## Context

Exactly-once end to end is not achievable; idempotent persisted effects give effectively-once behavior within defined boundaries.

## Decision

Assume delivery attempts repeat. Use stable client message IDs, unique constraints, acknowledgements, and deduplication.

**Idempotency rules:**
- Key is `(sender_id, client_message_id)`.
- Same key with same payload returns the original `message.accepted`.
- Same key with a different payload returns `idempotency_conflict` and stores nothing.
- Keys are retained as long as the message exists.

## Consequences

Clients must preserve keys across restarts; consumers must tolerate duplicate events.

## Alternatives considered

Not recorded in source.

## Revisit when

Not specified in source.

## Related rules

- `04_backend.md`
- `05_protocol.md`
- `12_release_gates.md`
