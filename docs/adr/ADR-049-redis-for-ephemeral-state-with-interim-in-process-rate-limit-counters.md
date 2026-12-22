# ADR-049: Redis for ephemeral state with interim in-process rate-limit counters

- **Status:** Accepted
- **Date:** 2026-12-22
- **Deciders:** project owner, 2026-12-22 (owner rule: accept when Claude, codex and codex2 agree; they agreed after a recorded multi-round review)

## Context

These states are short-lived and reconstructable. This decision supersedes ADR-008 and addresses limiter state described in ADR-045 and ADR-047.

## Decision

Use Redis for presence, wake-up pub/sub, rate limit counters, and (Phase 2) typing indicators. Never as an authoritative store.

**Presence design:**
- Key `presence:{user_id}:{device_id}` with TTL 60 seconds, refreshed by heartbeat.
- User is online if any device key exists.
- Presence changes are pushed only to counterparts who are currently connected; presence is never persisted.

Rate-limit counters may be held in-process while exactly one server instance serves traffic; per-connection limits (SEC-022) are inherently local. Per-user, per-handle and per-IP counters and the ADR-047 login-delay state (SEC-018–021) MUST move to Redis before a second instance serves traffic.

Bound limiter maps and evict expired keys without erasing active budgets or delays; if full, reject new-key admission rather than silently bypass protection. Implementation reaches shared limiter state. Test capacity exhaustion.

## Consequences

- **Positive:** Rate limiting works in-process while exactly one server instance serves traffic.
- **Negative:** Redis loss degrades presence and wake-up latency, but never correctness. Clients must not infer message loss from Redis state.

## Alternatives considered

Not recorded in ADR-008.

## Revisit when

Before a second server instance serves traffic (Phase 3).

## Related rules

- `docs/governance/09_security_privacy.md` (`SEC-018`, `SEC-019`, `SEC-020`, `SEC-021`, `SEC-022`)
- `docs/governance/01_decision_governance.md` (`DEC-002`, `DEC-012`)
- `docs/governance/02_architecture.md`
- `docs/governance/04_backend.md` (`BE-029`)
- `docs/governance/05_protocol.md`
- `docs/governance/11_operations.md`
- `docs/governance/12_release_gates.md`
