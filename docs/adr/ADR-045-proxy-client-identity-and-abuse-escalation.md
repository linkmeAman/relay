# ADR-045: Client identity at the tunnel boundary

- **Status:** Accepted
- **Date:** 2026-12-22
- **Deciders:** project owner, 2026-12-22 (owner rule: accept when Claude, codex and codex2 agree; they agreed after a recorded multi-round review)

## Context

`docs/qa/remote-friend-test.md:3` describes a publicly reachable temporary HTTPS tunnel while running; it does not prove a tunnel is running today. At `2c116c6`, `server/relay-server/src/transport/http/mod.rs:142` serves the router without peer ConnectInfo. Local tunneling hides the remote client's socket IP, while accepting arbitrary forwarded headers would permit forged limiter identities.

SEC-018–022 already fix login (10/15 minutes per handle/IP), registration (5/hour/IP), send (burst 20, refill 5/s), connects (20/minute/IP, at most 5 active devices/user), and frames (50/s sustained, burst 100). Those values are not open choices. SEC-018 leaves “increasing delay” unspecified; PRO-025 requires rate_limited with retry_after_ms and 4009 on continued frame abuse but does not select a threshold. [Plan owner decision 8](../plans/next-steps-2026-12-22.md) recommends trusting CF-Connecting-IP only from local cloudflared; it provides no numerical delay/escalation schedule.

## Decision

Obtain the socket peer through Axum ConnectInfo. In direct mode use that IP and ignore forwarded identity headers. In tunnel mode trust a single valid `CF-Connecting-IP` only from the dedicated local cloudflared ingress. Loopback alone is not proof of process identity: restrict that ingress so other local processes/untrusted containers cannot impersonate the proxy (dedicated network boundary or equivalently enforced local isolation), and verify that the Cloudflare edge overwrites any client-supplied `CF-Connecting-IP` before cloudflared forwards it. Do not enable trusted-header mode until that boundary and overwrite behavior are verified. A shared local listener without isolation must use peer identity and cannot claim correct per-client limits behind the tunnel. Reject missing, duplicate, malformed, list-valued or unexpected trusted-ingress headers; ignore X-Forwarded-For and other competing headers. Untrusted peers never get to select their limiter key. Treat canonically equivalent IPv4/mapped IPv6 consistently.

Use in-process limiting under `prj-docs/03_technology_stack.md` §2 (`governor`/`tower_governor`), subject to ADR-049. No raw IP, handle, forwarded-header value or credential belongs in new logs or metric labels. Login delay and frame escalation are addressed by ADR-047 and ADR-048.

Implementation reaches HTTP serving/extractors and login/register/connect callers, proxy runbook and remote QA procedure. Test forged headers from direct/untrusted/local peers, malformed/duplicate/missing headers, proxy overwrite/isolation, equivalent IP forms, separate clients behind the tunnel and shared NAT budgets. No remote-friend tunnel sessions until Phase 1b merges; before G4 verify actual trusted-boundary per-client behavior. This decision does not authorize a tunnel session.

## Consequences

- **Positive:** Keeps limiter keys tied to a verified ingress identity for rate limiting.
- **Negative:** Local isolation is operational work; trusting all loopback traffic is insufficient. Shared NAT users still share IP budgets.

## Alternatives considered

- **Peer IP only:** Safe fallback with no header trust, but tunnel users share the local peer budget; insufficient as final per-client G4 evidence.
- **Trust forwarded headers from everyone or all loopback clients:** Easier setup but spoofable without a proven proxy boundary; rejected.
- **Authenticated proxy identity / managed ingress:** Stronger isolation option for future hosting; requires a concrete deployment decision rather than assuming local process identity from an IP.

## Revisit when

Hosting Q4 changes ingress, another local process can reach trusted ingress, or remote abuse/NAT false positives appear.

## Related rules

- `docs/governance/01_decision_governance.md` (`DEC-001`, `DEC-003`, `DEC-004`, `DEC-010`, `DEC-011`)
- `docs/governance/09_security_privacy.md` (`SEC-001`, `SEC-018`, `SEC-019`, `SEC-020`, `SEC-021`, `SEC-022`)
- `docs/governance/05_protocol.md` (`PRO-025`, `PRO-029`)
- `docs/governance/12_release_gates.md` (`REL-023`)
- `docs/governance/13_workflow.md` (`WF-014`, `WF-034`)
