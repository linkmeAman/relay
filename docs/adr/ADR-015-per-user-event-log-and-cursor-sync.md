# ADR-015: Per-user event log and cursor sync

- **Status:** Accepted
- **Date:** 2026-12-07
- **Deciders:** project owner (G0 sign-off)

## Context

Per-conversation cursors make multi-device catch-up scale with the number of conversations. A global `BIGSERIAL` is unsafe for cursors because lower IDs can commit after higher ones are already read; per-user counters avoid that gap-visibility problem.

## Decision

Maintain `user_events` with a per-user `event_seq` allocated from a per-user counter row in the same transaction as the message. Devices sync from a single cursor.

**Rules:**
- Event types: `message.new`, `message.delivered`, `message.read`, `conversation.created`, `message.deleted`.
- Events store pointers (message id, conversation id, sequence), not duplicated bodies.
- Events are pruned after 30 days; older cursors trigger `sync.reset_required`.

## Consequences

Write amplification of one event row per member per action; cheap for 1:1.

## Alternatives considered

- **Per-conversation cursors:** Make multi-device catch-up scale with the number of conversations.
- **Global `BIGSERIAL`:** Unsafe for cursors because lower IDs can commit after higher ones are already read; per-user counters avoid that gap-visibility problem.

## Revisit when

Not specified in source.

## Related rules

- `04_backend.md`
- `05_protocol.md`
- `06_client_engine.md`
- `12_release_gates.md`
