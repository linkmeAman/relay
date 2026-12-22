# ADR-047: Login failure delay schedule

- **Status:** Proposed
- **Date:** 2026-12-22
- **Deciders:** project owner

## Context

SEC-018 leaves increasing login failure delay unspecified; the hard limits and key scopes remain unchanged.

## Decision

Keep the mandated limits and their key scopes unchanged. As a **new recommendation**, after the nth credential failure for a login `(handle, resolved IP)` in the existing 15-minute window, gate subsequent attempts for `min(2^(n-1), 30)` seconds: 1, 2, 4, 8, 16, then 30 seconds. Record the not-before instant and reject early requests with HTTP `429` `rate_limited` and a `Retry-After` header (whole seconds, rounded up) instead of sleeping inside a request. The hard 10-attempt ceiling still applies to all admitted login attempts regardless of outcome; successful login does not reset that budget. Recommend resetting the failure-delay streak on successful login or window expiry; early rejects do not extend it. Apply indistinguishable failure/delay behavior for unknown handles, without an account-existence oracle. These are proposed schedule/reset choices, not values already approved in SEC-018.

No raw IP, handle, forwarded-header value or credential belongs in new logs or metric labels. Shared state is addressed by ADR-049.

## Consequences

The schedule makes the unspecified policy testable; shared NAT users share IP budgets.

## Alternatives considered

Linear delay or a 60-second exponential cap; constant delay does not meet increasing delay.

## Revisit when

Measurements justify a different delay recommendation.

## Related rules

- `docs/governance/09_security_privacy.md` (`SEC-001`, `SEC-018`)
