# ADR-081: Retryable session refresh

- **Status:** Accepted (owner, 2027-01-01, in chat: yes to the question whether the phone may renew its login again for up to five minutes after a lost reply)
- **Date:** 2027-01-01
- **Deciders:** project owner

## Context

A refresh can commit while its reply is lost. The phone keeps the old token; its next refresh currently revokes the family and may sign it out. A timeout or app restart can also leave an earlier request running. Sign-out can remove local drafts, subject to ADR-061's failure handling.

## Decision

Allow a server-only retry on the existing refresh route. No client or wire change is needed. Keep only token hashes on the server. Let P be a rotated predecessor and S its current linked successor.

P may replace S only before five minutes have elapsed since P's original `rotated_at`, while P and S are unexpired, S is unused, unrotated, unrevoked and unreplaced, and the user, device and family remain active. Atomically mark S replaced, create a fresh successor and point P to it. Further replacements use the same original deadline. At exactly five minutes the exception is over.

| State or presentation | Result |
|---|---|
| Active, unrotated token | Mark first use and rotate normally; link its new successor |
| Rotated P with eligible S | Replace S and return a new successor |
| Rotated P with no link or ineligible S, including expired P | Revoke family, commit, then kick sockets |
| Replaced refresh token | Revoke family, commit, then kick sockets |
| Replaced access token | Reject before authorization or socket admission |
| Unknown, otherwise expired, revoked, or deleted | Reject; never issue credentials |

Replacement is its own state, never `revoked_at`: a revoked row currently makes the whole family inactive. Retain strict replay handling for legacy null links and expired rotated tokens. Preserve expiry, user/device/family checks, rate limits, redaction, revocation and ADR-052/ADR-054 socket and Redis fallback. Revocation or deletion that commits first prevents issuance; a reply already in flight cannot undo a later revocation.

### First use and replacement order

Successful HTTP bearer authentication, WebSocket upgrade, in-band `auth.refresh` after its user/device/family checks, and refresh of S count as use. An access token's signature and claims must be valid before the database check. A refresh marks use and rotates in the same transaction.

For an access request, first perform one database read that validates the session, user, device and family and reads `used_at` and replacement state together. If valid and `used_at` is already set, authorize without a write or device lock: a used successor can never be replaced. If empty, begin a transaction, lock the device row `FOR UPDATE` first, then lock S `FOR UPDATE`; recheck all validity and replacement conditions with fresh SQL reads, set `used_at` only if still empty, and commit before authorizing or admitting the socket. If another use won, recheck and accept without another write; if replacement or revocation won, reject. Never authorize from the initial read when `used_at` is empty. Take the time again after the locks are held: an access token may expire while the request waits, and a retry may pass the five minutes. Keep the existing leeway for access tokens.

For replacement, begin a transaction, lock the device `FOR UPDATE` first, then lock P and its current linked S in that order. Re-read the link and all eligibility checks after locking, mark S replaced, insert the new session, update P's link and commit before replying. Refresh uses the same device-first order and locks its session before marking and rotating it. If use commits first, P's replay revokes the family; if replacement commits first, S access fails and S refresh revokes the family. A lost race must never authorize on a stale read.

## Consequences

- **Positive:** This can recover a lost reply on existing 0.3.0 phones within five minutes.
- **Negative:** It adds a first-use write and device lock; measure authentication latency and contention. It does not recover a retry after five minutes. A late request after a successful retry can replace the phone's still-unused successor, or revoke the family if that successor was already used; reversed replies can leave a phone holding a replaced token.

- **Negative:** The exception weakens theft detection: a copied predecessor can obtain a replacement while the first successor is unused, instead of immediately revoking the family. Five minutes limits the replacement opportunity, not the lifetime of access obtained during it; further rotations can continue until a conflicting presentation or revocation.

- **Negative:** If the phone later presents the replaced access token, the server rejects it but that rejection alone does not revoke the family. The Relay app then refreshes with the replaced refresh token, which does: both sides are signed out. So a theft is noticed when the real phone next goes online; if it never does, it may never be noticed. If it presents the replaced refresh token, the server revokes the family and kicks its sockets; the existing Redis outage fallback still applies. If the phone instead presents P after the other successor has been used, that replay revokes the family.

## Alternatives considered

- **Client-made successor:** A phone could durably store a pending predecessor and successor, then retry the same pair. This avoids discarding a successor on a matching retry and can recover longer, but needs a new route, client releases and proven atomic durable secure storage on both platforms; existing phones would not benefit until updated. A copied complete pair also remains indistinguishable from a retry. Reject for this smaller server-only change.

- **No time limit:** Reject because it leaves the predecessor replacement opportunity open until expiry.

- **Do nothing:** Reject because a lost reply can still revoke a legitimate family and sign the user out.

## Migration, rollout and rollback

Use one additive forward migration `0019`: nullable `successor_id` self-reference with `ON DELETE SET NULL`, nullable `used_at` and `replaced_at`, and a unique index on non-null successor links. Existing rows remain null; no backfill. A null link on a rotated row means strict replay, never a new rotation. Preserve links and replaced tombstones while replay can matter; normal cleanup must not remove them early.

Account removal deletes sessions in ID-ordered batches. `ON DELETE SET NULL` clears links to rows deleted in an earlier batch, including links from rows in later batches; do not cascade-delete sessions. Removal must first make the account inactive, so clearing a link cannot enable recovery. Test both link directions across batches and retention cleanup.

Relay runs as one server process. Upgrade in this order: stop the old server, make a copy, migrate, start the new one. An old server ignores replacement state and could accept a replaced credential, so the two never run side by side on one database. Migrations only go forward: an old program does not accept the newer migration record. So the normal answer to a problem is to repair forward with the server stopped. Going back is only the complete restore of ADR-082, with its safeguards before reopening: it ends every session and password, moves the event counters ahead and loses everything since the copy. Never put an old database back without them, because that would revive removed devices and old passwords.

Use at most two PRs of about 400 lines each: (1) migration, repository, ordering and PostgreSQL tests; (2) authentication paths, rollout, compatibility and integration tests. Do not enable a partial contract; update SQLx offline metadata and relevant rules with the accepted decision.

## Required tests

- **Lost replies:** one and repeated losses inside the same fixed deadline, reversed replies, a late first request after the retry, and the exact boundary.
- **Time:** waiting for a database connection or a lock across the five minutes and across an expiry.
- **Use against replacement:** PostgreSQL barriers prove both commit orders and rejection of the loser; a replaced access token is refused at each entry point (HTTP, WebSocket upgrade, in-band refresh).
- **Theft:** the predecessor after its successor was used, a replaced refresh token, an expired predecessor and an old null link each revoke the family and close its sockets.
- **Revocation:** a retry against sign-out, password reset, device removal and account deletion; removal in linked batches and retention keep or clear links safely; the Redis outage fallback still closes sockets.
- **Migration and cost:** from the previous version with sessions in it, and the number of statements for a used and an unused access check. The wire does not change, which the contract tests prove.

## Decision changes

This record supersedes only ADR-017's refresh-token clause requiring every rotated-token reuse to revoke the family, and the equivalent sentence in ADR-024's refresh-token clause, with the exception above. SEC-006, TST-019 and REL-015 change with it: they require the exception and all other strict replay cases. TST-019's device revocation, Redis and socket requirements remain.

## Revisit when

Review at security release review, or when theft evidence, refresh lifetime, client credential binding or measured contention changes the trade-off.

## Related rules

[Decision governance](../governance/01_decision_governance.md) (`DEC-001`, `DEC-009`); [security](../governance/09_security_privacy.md) (`SEC-001`, `SEC-006`); [testing](../governance/10_testing_quality.md) (`TST-019`).
