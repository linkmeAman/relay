# ADR-003: Axum + Tokio backend

- **Status:** Accepted
- **Date:** 2026-12-07
- **Deciders:** project owner (G0 sign-off)

## Context

Strong ecosystem fit, async I/O, composable middleware, shared language.

## Decision

Use Axum for HTTP/WebSocket transport and Tokio as the runtime.

## Consequences

Async Rust has a learning curve. Blocking work (password hashing, large serialization) must run on `spawn_blocking` or a dedicated pool, never on async worker threads.

## Alternatives considered

Not recorded in source.

## Revisit when

Not specified in source.

## Related rules

- `04_backend.md`
- `09_security_privacy.md`
