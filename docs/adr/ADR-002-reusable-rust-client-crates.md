# ADR-002: Reusable Rust client crates

- **Status:** Accepted
- **Date:** 2026-12-07
- **Deciders:** project owner (G0 sign-off)

## Context

Reuse across mobile and future desktop; test core behavior without UI.

## Decision

Put shared domain, protocol, sync, storage, and networking code in separate Rust crates. The bridge crate is a thin facade over them.

## Consequences

Cross-platform abstractions can become over-generalized. Keep APIs small and platform-neutral. Create crates only when there is a second consumer or a clear dependency boundary.

## Alternatives considered

Not recorded in source.

## Revisit when

Not specified in source.

## Related rules

- `01_decision_governance.md`
- `02_architecture.md`
- `03_solid.md`
