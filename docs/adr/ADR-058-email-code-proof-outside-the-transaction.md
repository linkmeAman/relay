# ADR-058: Check Email Codes Outside the Transaction

- **Status:** Accepted (by the project owner, 2026-12-24)
- **Date:** 2026-12-24
- **Deciders:** project owner

## Context

Verify-email and reset-confirm currently hold a database transaction and user and code locks while Argon2 checks the code and hashes the new password. A pooled connection need not be held during these slow calculations. The result of a check outside the transaction is only a snapshot: a resend, another confirmation, expiry or account deletion can change its validity before the write.

## Decision

For both endpoints, validate request syntax and password policy first. On one short-lived connection, look up the user and read the newest code without a row lock using `user_id`, `purpose`, `used_at IS NULL`, `expires_at > now`, and `ORDER BY created_at DESC LIMIT 1`; release the connection before hashing. Perform exactly one Argon2id code verification per syntactically and policy-valid request: use the snapshot's hash when there is a candidate, otherwise the existing fixed dummy hash. Only a correct snapshot with `expires_at > now` immediately after verification may trigger password hashing; expiry is checked definitively in the transaction. Hashing keeps its existing bounded pool, shared with login and registration; code checks may wait there while other database work goes on. Request limits for code endpoints are not decided here and need a separate ADR, as ADR-051 says.

Then, for every request with a candidate code snapshot, whether the proof is right or wrong, begin a short transaction and lock the user, followed by the newest eligible code for that user and purpose. Recheck user eligibility, purpose, current expiry, code ID and hash, and that the code is unused and unburned. If the snapshot has changed or is no longer eligible, return `400 invalid_code` without retrying another code or charging a replacement. A wrong proof is counted only if its original snapshot still matches and is live under the locks: increment its attempts, burn it at five, and commit before returning `invalid_code`. A wrong request overtaken by replacement is not counted; it is never charged to the new code.

For a matching correct proof, retain the existing atomic effects and expiry checks through commit. Verification claims the handle, installs the chosen password, verifies the email, consumes the code, invalidates other codes and revokes devices and sessions. Reset consumes its code, changes the password and revokes devices and sessions without promoting a pending user. Retain ADR-050's savepoint and exact-index conflict handling, including expiry taking precedence over `409 handle_taken`, and the post-commit revocation notification. Storage and hash failures retain their existing error handling; incomplete writes roll back.

Transactions serialize on the user then code locks, not on the earlier hash work. The first transaction to commit its applicable result determines what the next sees: two correct submissions can yield at most one success; wrong submissions can count at most five times for a code; a resend or invalidation that wins first makes an older snapshot invalid. If a wrong submission commits before replacement, it may count against the old code. Lock order and the existing cross-purpose reset/verification ordering remain unchanged.

This replaces only ADR-031's **Atomicity → Verify and reset confirm** first sub-bullet's instruction to "then verify the code with Argon2 while both rows are locked" and the counting implication of its last sub-bullet: "Concurrent requests serialize on the row lock. A code can succeed at most once, and at most 5 wrong guesses are ever counted against one code". The single-use and at-most-five bounds remain. It also replaces ADR-051's **Atomic promotion and retries** steps 1–2 only insofar as they require holding locks through code verification and password hashing. From ADR-050's **Verification and conflict recovery** it replaces only the requirement in the first bullet to check the proof "Under ADR-031's user-then-code locks"; proof is still decided before handle occupancy, and no savepoint or conflict handling may undo wrong-proof accounting. ADR-050's remaining requirements, ADR-031's issue/resend locking and ADR-051's remaining promotion, reset, expiry, error and revocation requirements stay in force. The public responses and bodies remain unchanged, including uniform `invalid_code`, `204` and proof-gated `409`; validation and infrastructure errors retain their existing handling. Each valid request still performs one real or dummy code verification, including stale-snapshot paths, and at most one password hash.

Implementation requires PostgreSQL concurrency tests for simultaneous correct and wrong submissions, replacement, expiry, deletion and cross-purpose invalidation after snapshot; both orders of reset versus verification; and competing handle claims. Retain ADR-031's tests: ten parallel wrong verifies burn at ≤5 and a later correct attempt fails; two parallel correct verifies yield one `204`; five parallel resends issue one code; mixed resend, verify and reset finish within five seconds. Pause real and dummy hashing and password hashing to verify connections remain available, including while waiting for a permit. Retain expiry, rollback, failure-accounting, response and hash-count tests, and measure failure timing distributions. Implementation is blocked until this ADR is Accepted; upon acceptance, predecessor status lines link here and their Decision text stays unchanged.

## Consequences

- **Positive:** Single use and the five-attempt bound remain enforced transactionally while hashing uses the existing bounded pool.
- **Negative:** A valid proof can become stale during hashing and return `invalid_code`; some wrong attempts overtaken by replacement are not counted. Snapshot and concurrency tests add implementation work.

## Alternatives considered

- **Keep the lock:** preserves the current ordering but holds a connection during hashing.
- **A larger pool:** consumes more database resources while leaving the slow calculation inside the transaction.
- **A limit per address only:** does not remove the connection hold or replace the per-code correctness guarantees.

## Revisit when

Production measurements or a change to code issuance, hashing or database concurrency show that the snapshot and short transaction no longer meet the required behavior.

## Related rules

- `docs/governance/01_decision_governance.md` (`DEC-001`, `DEC-003`, `DEC-004`, `DEC-012`)
- `docs/governance/04_backend.md` (`BE-030`, `BE-032`), `docs/governance/09_security_privacy.md` (`SEC-001`–`SEC-003`, `SEC-018`–`SEC-022`), `docs/governance/10_testing_quality.md` (`TST`)
- ADR-031, ADR-034, ADR-038, ADR-050, ADR-051
