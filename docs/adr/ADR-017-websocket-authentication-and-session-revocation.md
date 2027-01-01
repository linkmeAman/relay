# ADR-017: WebSocket authentication and session revocation

- **Status:** Superseded by [ADR-052](ADR-052-bounded-websocket-close.md) (only the clause that gateways close matching connections with 4002 immediately) and by [ADR-081](ADR-081-retryable-session-refresh.md) (only the clause that every reuse of a rotated refresh token revokes the family: a retry within five minutes may be answered); the rest stays in force
- **Date:** 2026-12-07
- **Deciders:** project owner (G0 sign-off)

## Context

Header auth is simplest and safest for native clients; in-band refresh avoids reconnect storms at token expiry.

## Decision

- Mobile clients send `Authorization: Bearer <access token>` on the WebSocket upgrade request. Tokens are never placed in query strings. Browser or WebView clients (future desktop) obtain a single-use, 30-second WebSocket ticket over HTTPS and present it on upgrade.
- Access tokens last 15 minutes. Before expiry the client sends an in-band `auth.refresh` frame with a new token. The server allows a 30 second grace, then closes with code 4001.
- Refresh tokens are opaque, stored hashed, rotate on each use, and belong to a family. Reuse of a rotated token revokes the entire family.
- Revoking a device or session sets `revoked_at` and publishes a control message on `user:{id}`; gateways close matching connections with code 4002 immediately.
- If Redis is unavailable, revocation takes effect at the next token refresh (at most 15 minutes). This is an accepted, documented trade-off.

## Consequences

Not specified in source.

## Alternatives considered

- **Tokens in query strings:** Tokens are never placed in query strings; header auth is simplest and safest for native clients.
- **Reconnect at token expiry:** In-band refresh avoids reconnect storms at token expiry.

## Revisit when

Not specified in source.

## Related rules

- `05_protocol.md`
- `06_client_engine.md`
- `08_ui_design_and_decisions.md`
- `09_security_privacy.md`
- `10_testing_quality.md`
- `12_release_gates.md`
