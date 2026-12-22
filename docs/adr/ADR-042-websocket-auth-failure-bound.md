# ADR-042: Terminal bound for repeated post-refresh WebSocket authentication failure

- **Status:** Accepted
- **Date:** 2026-12-22
- **Deciders:** project owner, 2026-12-22 (owner rule: accept when Claude, codex and codex2 agree; they agreed after a recorded multi-round review)

## Context

At `2c116c6`, `crates/relay-core/src/chat/sync_driver.rs:250` finishes a requested HTTPS rotation before retrying; `:345` requests another refresh on unchanged-token Unauthorized. `:355` already uses jittered backoff. The unbounded case requires successful HTTPS refresh followed by repeated socket/upgrade Unauthorized, not a rejected refresh. Credential rejection and `4002` clear/sign out at `:330`; they must retain that behavior.

`crates/relay-core/src/account/session.rs:94` already returns no proactive refresh deadline for exact/past expiry, avoiding the previously identified timer spin. This proposal must preserve that fix rather than describe it as outstanding. Existing tests in `crates/relay-core/tests/sync_driver.rs` cover repeated Unauthorized and rejected refresh.

PRO-020/CE-043 specify refresh/reconnect for `4001`; UID-023 specifies silent transient reconnect. None supplies a terminal bound. [Plan owner decision 8](../plans/next-steps-2026-12-22.md) recommends three consecutive failures, reset on caught-up, resume or manual retry, with credentials retained.

## Decision

Recommend **3 consecutive qualifying post-refresh authentication failures** per active session/driver retry sequence. A qualifying failure is socket/upgrade Unauthorized using the access token produced by a completed successful HTTPS refresh (including in-band rotation), before sync reaches caught-up. The initial Unauthorized only requests refresh and does not count; trying a token rotated by another task does not consume an additional refresh merely because the previous socket failed. Count at most once per rejected connection attempt. Transient transport failures neither increment nor reset this sequence; a successful upgrade or another successful HTTPS refresh alone does not reset it.

On the third qualifying failure, stop automatic socket attempts and further refreshes for this sequence, retain the latest rotated credentials and pending sends, and expose a retryable connection-failed state with localized “Can't connect – Retry” guidance. Reset the counter on receipt of `sync.caught_up` (`SyncCaughtUp`), a real lifecycle resume, or explicit manual retry. Ordinary sends and retry timers must not silently restart a stopped sequence. Scope counters and events to the current session so stale results cannot stop a successor.

This decision creates a narrow terminal exception to PRO-020 and CE-043: after the third qualifying post-refresh failure, the client stops automatic `4001` recovery until a real lifecycle resume or manual retry. It also permits the retryable connection-failed guidance specified above instead of UID-023's silent transient reconnect UX. Ordinary transient `4001` recovery remains silent, and no modal is proposed. Rejected HTTPS credentials and actual `4002` still sign out immediately; unsupported-version still requires update. Finish and publish any already-started single-use refresh before cancellation exits (CE-042).

Implementation must update shared driver/state consumers (core runtime, handwritten bridge mapping, Flutter connection status/retry and CLI), associated close-code guidance and the wording of `PRO-020`, `CE-043` and `UID-023` after acceptance, without implementing on ADR-040 or ADR-036 while they remain Proposed. Preserve the existing second-Unauthorized/rejected-refresh test; add threshold, caught-up/resume/manual reset, in-band rotation, transient interleaving, cancellation and session-fence tests. Verify past-expiry timestamps still cannot spin.

## Consequences

- **Positive:** Bounds an otherwise endless refresh/socket loop without deleting valid credentials or queued messages.
- **Negative:** Persistent server/proxy misconfiguration needs explicit retry or resume; callers need a visible stopped state. Three is a proposed starting policy, not a measured optimum.

## Alternatives considered

- **1 failure:** Stops sooner but may turn a recoverable timing race into a visible failure.
- **5 failures:** More tolerance at the cost of more rotations and delay; an owner-selectable alternative to 3.
- **Elapsed-time budget:** Handles variable retry timing but needs a new duration and clock policy.
- **Unlimited retries:** Current backoff bounds frequency but not total attempts.
- **Forced sign-out at threshold:** Deletes potentially valid credentials despite successful HTTPS refresh; not recommended.

## Revisit when

Field evidence shows false stops, normal session expiry reaches the bound, or the accepted reconnect/lifecycle contract changes.

## Related rules

- `docs/governance/01_decision_governance.md` (`DEC-001`, `DEC-003`, `DEC-004`, `DEC-010`, `DEC-011`)
- `docs/governance/05_protocol.md` (`PRO-020`, `PRO-029`, `PRO-030`)
- `docs/governance/06_client_engine.md` (`CE-041`, `CE-042`, `CE-043`)
- `docs/governance/08_ui_design_and_decisions.md` (`UID-021`, `UID-022`, `UID-023`, `UID-041`)
- `docs/governance/09_security_privacy.md` (`SEC-001`)
- `docs/governance/13_workflow.md` (`WF-034`)
