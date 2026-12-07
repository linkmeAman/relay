# ADR-004: Modular monolith first

- **Status:** Accepted
- **Date:** 2026-12-07
- **Deciders:** project owner (G0 sign-off)

## Context

Simpler transactions, debugging, deployment, and ownership.

## Decision

Deploy one backend application with internal domain modules.

## Consequences

Requires disciplined boundaries: modules communicate through application-layer interfaces, not by reaching into each other's tables. Scale vertically and horizontally before extracting services.

## Alternatives considered

Not recorded in source.

## Revisit when

Not specified in source.

## Related rules

- `01_decision_governance.md`
- `02_architecture.md`
- `03_solid.md`
- `04_backend.md`
- `11_operations.md`
