# ADR-008: Redis for ephemeral state

- **Status:** Superseded by ADR-049
- **Date:** 2026-12-07
- **Deciders:** project owner (G0 sign-off)

## Context

These states are short-lived and reconstructable.

## Decision

Use Redis for presence, wake-up pub/sub, rate limit counters, and (Phase 2) typing indicators. Never as an authoritative store.

**Presence design:**
- Key `presence:{user_id}:{device_id}` with TTL 60 seconds, refreshed by heartbeat.
- User is online if any device key exists.
- Presence changes are pushed only to counterparts who are currently connected; presence is never persisted.

## Consequences

Redis loss degrades presence and wake-up latency, but never correctness. Clients must not infer message loss from Redis state.

## Alternatives considered

Not recorded in source.

## Revisit when

Not specified in source.

## Related rules

- `02_architecture.md`
- `04_backend.md`
- `05_protocol.md`
- `11_operations.md`
- `12_release_gates.md`
