# ADR-047: Login failure delay schedule

- **Status:** Accepted
- **Date:** 2026-12-22
- **Deciders:** project owner, 2026-12-22 (owner rule: accept when Claude, codex and codex2 agree; they agreed after a recorded multi-round review)

## Context

SEC-018 leaves increasing login failure delay unspecified; the hard limits and key scopes remain unchanged.

## Decision

Keep the mandated limits and their key scopes unchanged. As a **new recommendation**, after the nth credential failure for a login `(handle, resolved IP)` in the existing 15-minute window, gate subsequent attempts for `min(2^(n-1), 30)` seconds: 1, 2, 4, 8, 16, then 30 seconds. Record the not-before instant and reject early requests with HTTP `429` `rate_limited` and a `Retry-After` header (whole seconds, rounded up) instead of sleeping inside a request. The hard 10-attempt ceiling still applies to all admitted login attempts regardless of outcome; successful login does not reset that budget. Recommend resetting the failure-delay streak on successful login or window expiry; early rejects do not extend it. Apply indistinguishable failure/delay behavior for unknown handles, without an account-existence oracle. These are proposed schedule/reset choices, not values already approved in SEC-018.

No raw IP, handle, forwarded-header value or credential belongs in new logs or metric labels. Shared state is addressed by ADR-049. This decision does not alter ADR-031 resend/reset limits. Implementation reaches login callers and shared limiter state. Test clock-driven delay, refill and reset, and unknown-handle indistinguishability.

## Consequences

- **Positive:** Makes the previously unspecified SEC-018 delay policy testable.
- **Negative:** Shared NAT users still share IP budgets.

## Alternatives considered

- **Linear delay (1, 2, 3… seconds) or exponential cap of 60 seconds:** Owner alternatives to the proposed 30-second exponential cap. Constant delay does not meet “increasing delay.”

## Revisit when

Measurements justify a different delay recommendation.

## Related rules

- `docs/governance/09_security_privacy.md` (`SEC-001`, `SEC-018`)
