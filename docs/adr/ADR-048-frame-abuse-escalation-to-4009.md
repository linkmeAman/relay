# ADR-048: Frame-abuse escalation to 4009

- **Status:** Accepted
- **Date:** 2026-12-22
- **Deciders:** project owner, 2026-12-22 (owner rule: accept when Claude, codex and codex2 agree; they agreed after a recorded multi-round review)

## Context

PRO-025 requires rate_limited and 4009 on continued frame abuse but does not select a threshold.

## Decision

For PRO-025, **new recommendation:** send rate_limited on the first frame-bucket rejection and close with `4009` on the **second rejected frame on that connection before refill next admits a frame**. An admitted frame resets this rejection streak; closing discards it. Per-user send throttling alone does not increment this frame-abuse counter. This gives a warning before escalation and defines “continue” without inventing a time window. Retain client backoff after 4009. Implementation reaches WS frame handling. Test clock-driven refill/reset and the 4009 threshold.

## Consequences

- **Positive:** Makes the previously unspecified PRO-025 escalation threshold testable.
- **Negative:** A legitimate client that pipelines more than the SEC-022 burst is closed before it can read the warning; today `go_live` sends every pending send at once (`crates/relay-sync/src/lib.rs:323`). Pending sends remain durable; paced recovery after 4009 must be verified, including when the warning frame was not received. The second-rejection escalation may disconnect noisy clients quickly.

## Alternatives considered

- **Close on third rejected frame, or after sustained rejection for 1 second:** More tolerance, but additional abuse or timing state. Immediate first-rejection close gives no warning opportunity.

## Revisit when

Measurements justify a different escalation recommendation.

## Related rules

- `docs/governance/05_protocol.md` (`PRO-025`, `PRO-029`)
- `docs/governance/09_security_privacy.md` (`SEC-022`)
