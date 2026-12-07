# ADR-009: Redis pub/sub wake-ups first, NATS JetStream later

- **Status:** Accepted
- **Date:** 2026-12-07
- **Deciders:** project owner (G0 sign-off)

## Context

The durable user event log already provides replay, so the bus only needs low-latency hints. This avoids operating a broker before there is a need.

## Decision

Define a `WakeBus` interface. Ship with an in-process implementation, move to Redis pub/sub when a second backend instance is needed, and adopt NATS JetStream only when durable stream consumers or replay across multiple services are required.

## Consequences

Redis pub/sub is fire-and-forget; the safety poll and reconnect sync are mandatory, not optional.

## Alternatives considered

- **NATS JetStream (upfront):** Deferred; adopt NATS JetStream only when durable stream consumers or replay across multiple services are required. Avoids operating a broker before there is a need.

## Revisit when

Multiple independent consumers (search, analytics, moderation) need durable ordered streams.

## Related rules

- `01_decision_governance.md`
- `02_architecture.md`
- `03_solid.md`
- `04_backend.md`
- `11_operations.md`
