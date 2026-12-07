# ADR-005: PostgreSQL as message source of truth

- **Status:** Accepted
- **Date:** 2026-12-07
- **Deciders:** project owner (G0 sign-off)

## Context

Durable transactions, constraints, indexing, reliable history queries.

## Decision

Persist accepted messages, per-user events, and outbox rows in PostgreSQL in a single transaction per send.

## Consequences

Database write capacity and connection pools become the scaling constraint; benchmark and tune before adding complexity. The send transaction takes a short row lock on the conversation counter and on each member's event counter (see ADR-014, ADR-015).

## Alternatives considered

Not recorded in source.

## Revisit when

Not specified in source.

## Related rules

- `02_architecture.md`
- `03_solid.md`
- `04_backend.md`
