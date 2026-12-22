# ADR-040: Close code for a replaced device connection

- **Status:** Accepted
- **Date:** 2026-12-16
- **Deciders:** project owner, 2026-12-22 (owner rule: accept when Claude, codex and codex2 agree; they agreed after a recorded multi-round review)

## Context

The registry holds one live connection per user and device. Registering a successor cancels the previous connection using the same token as revocation; the connection closes with `4002 SessionRevoked`. In [device QA finding F1](../qa/device-run-2026-12-16.md), a CLI send displaced a listener on the same device, which cleared valid credentials. Overlapping mobile reconnects may encounter the same issue; that was not verified on a phone. Other devices are independent. [ADR-017](ADR-017-websocket-authentication-and-session-revocation.md) and `SEC-011` require actual revocation to close matching connections with `4002`. [ADR-027](ADR-027-chat-http-surface.md) keeps sending on WebSocket.

The current server behaviour already conflicts with `PRO-019`: that rule allows server-initiated closes only with the documented private codes in their exact meanings, and `4002` means a revoked session or device, not a replaced connection. Changing it needs an owner decision on this ADR, so the server is left unchanged for now.

An interim client mitigation verified `4002` with [ADR-031](ADR-031-email-codes-resend-and-me.md)'s `GET /v1/me` before clearing credentials. It was withdrawn from the CLI and the client core because it conflicts with the binding MUST rules `CE-043` and `PRO-020`: on `4002` the client must clear the local session, stop reconnecting and signal sign-out. Agents cannot waive MUST rules. The withdrawn code is parked on a branch for the owner as option C below. Clients now follow `CE-043` and `PRO-020` exactly.

The CLI avoids F1 without touching `4002` handling: `relay listen` holds an exclusive OS lock in its config directory while it runs, and `relay send` (or a second `relay listen`) on the same config directory refuses before opening a socket and asks the user to send from a second device profile. The OS releases the lock when a listener exits or crashes. A different config directory logs in as a separate device, so its socket never replaces the listener's. The mobile app runs one engine and one socket per install, so this guard has no mobile counterpart; overlapping mobile reconnects remain unverified.

The shared enum defines `4001`, `4002`, `4003`, `4008`, `4009`, and `4010`. No `4011` assignment, protocol documentation or reset close exists; `sync.reset_required` is a JSON frame whose optional head is described by [ADR-029](ADR-029-snapshot-event-head.md). A search of code and protocol docs found no `4012` reference; recheck before implementation.

## Decision

Recommend option A for the owner to decide. If accepted, assign application close code `4012` to “replaced by a newer connection of this device.” The displaced client must not automatically reconnect on this close or clear credentials; a later user-initiated connection, or an app resume (`PRO-030`), may connect normally. Keep `4002` for actual device or session revocation, including all matching live connections and the existing Redis-outage fallback. Distinguish replacement from revocation in the server cancellation path, including races, so a real revocation cannot be lost or misreported as replacement.

Before enabling `4012` on servers, demonstrate a safe unknown-close default for deployed N-1 clients: preserve credentials, avoid an unbounded replacement/reconnect loop, and retain revocation enforcement. The current network decoder maps unknown codes to `WsError::Closed(code)`; this alone does not establish the behavior of every older core and CLI consumer. Ship a compatible client first or use a verified version-aware rollout. Assess whether the semantic change is breaking under `PRO-015`; if so, increment the envelope version and support N and N-1 for a documented deprecation window. Do not assume an unknown code automatically meets that rule. Until owner acceptance and a safe rollout, clients treat every `4002` as a sign-out (`CE-043`, `PRO-020`), and the CLI prevents same-device replacement by refusing a concurrent connection.

If accepted, implementation would:

1. Add the code to the shared `relay-protocol` enum and its mapping tests; update the protocol close-code documentation, the governance close-code table, and the code lists in `PRO-019`, `PRO-020` and `CE-043`. Preserve `PRO-033` and `SEC-011` for real revocation.
2. Add or update relevant protocol examples and golden fixtures, with client/server assertions; label the implementation PR `compat` and document deployed-client impact when fixtures change (`PRO-005`).
3. Separate server replacement and revocation signals and test successor registration, cleanup, revocation and their races, including different devices.
4. Update network decoding, core lifecycle and CLI consumers to stop automatic retries on replacement without deleting credentials. Test unknown codes, N-1 clients, overlapping connections, durable sync and actual revocation. Verify rollout ordering before enabling the new code.

## Consequences

- **Positive:** Replacement becomes distinct from revocation, preserving valid credentials and the one-connection-per-device model. Different devices continue to receive events independently, and genuine revocation retains the `4002` security contract.
- **Negative:** A new wire code, client changes and staged compatibility evidence are required. Older clients may retry an unknown close and displace a newer socket repeatedly; no deployment is safe merely because they do not recognize `4012`. The displaced process stops receiving live events until explicitly reconnected, so callers must surface that state without losing pending work.

## Alternatives considered

- **B — Allow concurrent sockets per device:** No new close code is needed, so N-1 close decoding is unaffected, but fan-out, cursor/ack ordering, resource limits and cleanup need redesign and tests. Revocation must close every matching socket (`SEC-011`, `PRO-033`); otherwise a revoked connection could remain active. Multiple devices remain independent, but multiple sockets per device change the current registry semantics. Update server and client tests and any affected protocol documentation or fixtures; apply `compat` and document impact for fixture changes. Verify N/N-1 behavior and versioning under `PRO-015` if wire semantics change.
- **C — Keep `4002` and rely on client verification:** This is the withdrawn interim mitigation, parked for the owner. Accepting it would need a superseding ADR that changes the MUST rules `CE-043` and `PRO-020`, and it still leaves the server in conflict with `PRO-019`. An independent review also found that a `GET /v1/me` rejection of an expired access token is not proof of revocation, and that a driver stopped after a confirmed replacement stayed marked live in the supervisor. No new wire code or close-code fixture is needed; `SEC-011` and real revocation remain unchanged. Updated clients can distinguish an active session via `/v1/me`, but outages, expired access tokens and refresh failures must not cause deletion without confirmed revocation. Old N-1 clients still clear valid credentials on replacement, so a client-first rollout and compatibility evidence are essential. The one-socket-per-device and independent multi-device semantics remain; overlapping clients may still compete for the socket. Update core/CLI and revocation tests and any affected fixtures; apply `compat` and document impact if fixtures change. Check `PRO-015` if verification changes wire semantics.

## Revisit when

- Deployed N-1 clients cannot safely handle unknown close codes, or version negotiation cannot support a safe staged rollout.
- Concurrent same-device sockets, device identity, revocation, or client reconnect requirements change.

## Related rules

- [Decision governance](../governance/01_decision_governance.md) (`DEC-001`, `DEC-003`, `DEC-009`, `DEC-011`)
- [Protocol](../governance/05_protocol.md) (`PRO-001`, `PRO-004`, `PRO-005`, `PRO-015`, `PRO-019`, `PRO-020`, `PRO-033`)
- [Client engine](../governance/06_client_engine.md) (`CE-043`)
- [Security](../governance/09_security_privacy.md) (`SEC-011`, `SEC-012`)
