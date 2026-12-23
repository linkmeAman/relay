# ADR-054: Redis revocation timing and limits

- **Status:** Accepted
- **Date:** 2026-12-23
- **Deciders:** project owner, 2026-12-23 (owner rule: accept when Claude, codex and codex2 agree; they agreed after a recorded multi-round review)

## Context

Redis accelerates revocation but PostgreSQL remains authoritative. Recovery and dependency stalls need bounded work without defeating SEC-012 or ADR-052. Existing decisions do not specify these values.

## Decision

- Redis connection timeout: **2 seconds**, to bound a stalled dial while allowing ordinary local network variation.
- Redis command timeout: **2 seconds**, to bound an unacknowledged subscribe, unsubscribe or publish.
- Reconnect backoff: **exponential, starting at 1 second and capped at 30 seconds, with full jitter within each cap**, to limit outage load and synchronized reconnects.
- Reconciliation: **at least 1 second between recovery batch starts**, with event-driven notification, to bound query rate without relying on polling alone.
- Recovery batch: **at most 100 sessions**, to bound a query while covering 5,000 sessions in 50 batches.
- Recovery timeout: **2 seconds for the entire batch, including pool acquisition**, matching the command budget and bounding stalled recovery.
- Subscription reconciliation: **at most 100 subscribes and 100 unsubscribes per round**, to bound each turn while allowing both kinds of work to progress.
- Retained zero-count users: when **more than 5,000** wait, discard the Redis connection and start a new epoch, to clear accumulated subscriptions without an unbounded serial unsubscribe backlog.
- SEC-012 check: begin **3 seconds before token expiry** with a **1-second total timeout including pool acquisition**; on current-check failure or timeout stop work and delivery. This leaves two seconds for ADR-052’s socket deadline.

## Consequences

- **Positive:** Recovery load and outage enforcement have explicit, testable bounds.
- **Negative:** Stalls can disconnect valid sessions. Fifty batches require at least **49 seconds between first and last starts**, plus subscription and query completion time.

## Alternatives considered

- **Unbounded waits:** rejected because stalled dependencies could defeat enforcement.
- **Check at expiry:** rejected because no time remains for fail-closed enforcement and the socket deadline.

## Revisit when

Load tests reveal pool saturation, unacceptable recovery time or false disconnects, or the access-token lifetime or ADR-052 deadline changes.

## Related rules

- [Security](../governance/09_security_privacy.md): `SEC-010`, `SEC-011`, `SEC-012`.
- [Backend](../governance/04_backend.md): `BE-031`.
- [Operations](../governance/11_operations.md): `OPS-016`.
