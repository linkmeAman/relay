# ADR-045: Client identity and abuse escalation at the tunnel boundary

- **Status:** Proposed
- **Date:** 2026-12-22
- **Deciders:** project owner

## Context

`docs/qa/remote-friend-test.md:3` describes a publicly reachable temporary HTTPS tunnel while running; it does not prove a tunnel is running today. At `2c116c6`, `server/relay-server/src/transport/http/mod.rs:142` serves the router without peer ConnectInfo. Local tunneling hides the remote client's socket IP, while accepting arbitrary forwarded headers would permit forged limiter identities.

SEC-018–022 already fix login (10/15 minutes per handle/IP), registration (5/hour/IP), send (burst 20, refill 5/s), connects (20/minute/IP, at most 5 active devices/user), and frames (50/s sustained, burst 100). Those values are not open choices. SEC-018 leaves “increasing delay” unspecified; PRO-025 requires rate_limited with retry_after_ms and 4009 on continued frame abuse but does not select a threshold. [Plan owner decision 8](../plans/next-steps-2026-12-22.md) recommends trusting CF-Connecting-IP only from local cloudflared; it provides no numerical delay/escalation schedule.

## Decision

Recommend one explicit tunnel ingress policy, subject to owner acceptance:

1. Obtain the socket peer through Axum ConnectInfo. In direct mode use that IP and ignore forwarded identity headers. In tunnel mode trust a single valid `CF-Connecting-IP` only from the dedicated local cloudflared ingress. Loopback alone is not proof of process identity: restrict that ingress so other local processes/untrusted containers cannot impersonate the proxy (dedicated network boundary or equivalently enforced local isolation), and ensure cloudflared overwrites client-supplied identity headers. Do not enable trusted-header mode until that boundary and overwrite behavior are verified. A shared local listener without isolation must use peer identity and cannot claim correct per-client limits behind the tunnel. Reject missing, duplicate, malformed, list-valued or unexpected trusted-ingress headers; ignore X-Forwarded-For and other competing headers. Untrusted peers never get to select their limiter key. Treat canonically equivalent IPv4/mapped IPv6 consistently.
2. Keep the mandated limits and their key scopes unchanged. As a **new recommendation**, after the nth credential failure for a login `(handle, resolved IP)` in the existing 15-minute window, gate subsequent attempts for `min(2^(n-1), 30)` seconds: 1, 2, 4, 8, 16, then 30 seconds. Record the not-before instant and reject early requests with `rate_limited`/`retry_after_ms` instead of sleeping inside a request. The hard 10-attempt ceiling still applies to all admitted login attempts regardless of outcome; successful login does not reset that budget. Recommend resetting the failure-delay streak on successful login or window expiry; early rejects do not extend it. Apply indistinguishable failure/delay behavior for unknown handles, without an account-existence oracle. These are proposed schedule/reset choices, not values already approved in SEC-018.
3. For PRO-025, **new recommendation:** send rate_limited on the first frame-bucket rejection and close with `4009` on the **second rejected frame on that connection before refill next admits a frame**. An admitted frame resets this rejection streak; closing discards it. Per-user send throttling alone does not increment this frame-abuse counter. This gives a warning before escalation and defines “continue” without inventing a time window. Retain client backoff after 4009.
4. Bound limiter maps and evict expired keys without erasing active budgets or delays; if full, reject new-key admission rather than silently bypass protection. Use in-process limiting only under the plan's existing stack authority; move shared counters to Redis with Phase 3/ADR-008. No raw IP, handle, forwarded-header value or credential belongs in new logs or metric labels.

Implementation reaches HTTP serving/extractors and login/register/connect callers, shared limiter state, WS frame handling, proxy runbook and remote QA procedure. Test forged headers from direct/untrusted/local peers, malformed/duplicate/missing headers, proxy overwrite/isolation, equivalent IP forms, separate clients behind the tunnel, shared NAT budgets, clock-driven delay/refill/reset, capacity exhaustion and 4009 threshold. No remote-friend tunnel sessions until Phase 1b merges; before G4 verify actual trusted-boundary per-client behavior. This draft does not authorize a tunnel session or alter ADR-031 resend/reset limits.

## Consequences

- **Positive:** Keeps limiter keys tied to a verified ingress identity and makes two previously unspecified abuse policies testable.
- **Negative:** Local isolation is operational work; trusting all loopback traffic is insufficient. Shared NAT users still share IP budgets, and the proposed second-rejection escalation may disconnect noisy clients quickly.

## Alternatives considered

- **Peer IP only:** Safe fallback with no header trust, but tunnel users share the local peer budget; insufficient as final per-client G4 evidence.
- **Trust forwarded headers from everyone or all loopback clients:** Easier setup but spoofable without a proven proxy boundary; rejected.
- **Authenticated proxy identity / managed ingress:** Stronger isolation option for future hosting; requires a concrete deployment decision rather than assuming local process identity from an IP.
- **Linear delay (1, 2, 3… seconds) or exponential cap of 60 seconds:** Owner alternatives to the proposed 30-second exponential cap. Constant delay does not meet “increasing delay.”
- **Close on third rejected frame, or after sustained rejection for 1 second:** More tolerance, but additional abuse or timing state. Immediate first-rejection close gives no warning opportunity.

## Revisit when

Hosting Q4 changes ingress, another local process can reach trusted ingress, remote abuse/NAT false positives appear, or measurements justify a different delay/escalation recommendation.

## Related rules

- `docs/governance/01_decision_governance.md` (`DEC-001`, `DEC-003`, `DEC-004`, `DEC-010`, `DEC-011`)
- `docs/governance/09_security_privacy.md` (`SEC-001`, `SEC-018`, `SEC-019`, `SEC-020`, `SEC-021`, `SEC-022`)
- `docs/governance/05_protocol.md` (`PRO-025`, `PRO-029`)
- `docs/governance/12_release_gates.md` (`REL-023`)
- `docs/governance/13_workflow.md` (`WF-014`, `WF-034`)
