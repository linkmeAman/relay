# ADR-014: Per-conversation sequence allocation

- **Status:** Accepted
- **Date:** 2026-12-07
- **Deciders:** project owner (G0 sign-off)

## Context

`MAX()+1` races under concurrency; database sequences leave gaps and do not give per-conversation numbering. The row lock serializes senders per conversation, and a rollback also rolls back the increment, so committed messages remain gapless.

## Decision

Allocate `sequence_number` from a counter row: `UPDATE conversation_counters SET last_sequence = last_sequence + 1 WHERE conversation_id = $1 RETURNING last_sequence`, inside the send transaction.

**Rules:**
- Look up the idempotency key first (fast path with no lock); on a unique violation from a race, roll back and return the existing message.
- Lock order is always: conversation counter, then member event counters sorted by `user_id`. This prevents deadlocks across conversations sharing users.

## Consequences

One hot conversation serializes writes. Acceptable for 1:1; revisit for large groups.

## Alternatives considered

- **`MAX()+1`:** Races under concurrency.
- **Database sequences:** Leave gaps and do not give per-conversation numbering.

## Revisit when

Not specified in source.

## Related rules

- `04_backend.md`
- `10_testing_quality.md`
- `12_release_gates.md`
