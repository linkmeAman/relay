# ADR-011: Push notifications for background delivery

- **Status:** Accepted
- **Date:** 2026-12-07
- **Deciders:** project owner (G0 sign-off)

## Context

iOS and Android control background execution. Silent pushes are throttled and unreliable on iOS, so visible alerts are the baseline.

## Decision

Use APNs and FCM for background wake-ups and alerts. Do not rely on a live WebSocket while suspended.

**Rules:**
- MVP payloads carry no message content: a generic "New message" alert plus a conversation identifier.
- Push is a hint; the client always syncs from the server.
- Invalid or expired tokens reported by providers are removed from `devices`.

## Consequences

Generic alerts are less rich; richer previews require a notification service extension and are tied to the E2EE decision.

## Alternatives considered

- **Live WebSocket while suspended:** Do not rely on a live WebSocket while suspended; iOS and Android control background execution.
- **Silent pushes as baseline:** Silent pushes are throttled and unreliable on iOS, so visible alerts are the baseline.

## Revisit when

Not specified in source.

## Related rules

- `03_solid.md`
- `06_client_engine.md`
- `08_ui_design_and_decisions.md`
- `09_security_privacy.md`
- `12_release_gates.md`
