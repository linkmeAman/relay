# ADR-062: Account Deletion with Parked History

- **Status:** Accepted (by the project owner, 2026-12-25)
- **Date:** 2026-12-25
- **Deciders:** project owner
- **Affects:** ADR-022 and ADR-019 (deleted-account retention exceptions); ADR-029 (history compatibility); ADR-053 (event readers); ADR-056 (whole-history updates); ADR-059 (push attempt cleanup).

## Context

ADR-022 removes credentials and devices, retains a tombstone and parks messages. This applies to ordinary chats without Memes; encrypted bodies remain, without a legal erasure promise.

## Decision

**Compatibility.** Make sender device nullable, retaining its foreign key; only deletion clears it for that sender's messages. History sends all-zero `sender_device_id` for empty values; invent no database device. Deploy null-tolerant readers first, auditing joins, authorization and serializers; test the oldest supported app. After the first empty value, roll back only to a tolerant server. Make email and password hash nullable: require both for non-deleted users, verified or not, neither for deleted users. Keep case-insensitive email uniqueness and the partial live-handle index. Replace deleted handles with valid non-identifying placeholders; never resolve deleted users by handle or email. Membership uses immutable UUIDs.

**Immediate action.** Require authenticated confirmation. Under ADR-065's eligibility barrier then user lock (`FOR NO KEY UPDATE`), mark deleted, clear email, password and verification, replace the handle, invalidate credentials and session families, and delete email codes and legacy tokens. Reject every request, refresh and socket path, including existing access tokens. Close sockets and invalidate caches after commit, with durable retry and bounded propagation. Writes and sign-ins recheck the tombstone under lock. Email and handle become reusable at commit; unique indexes and retries handle races. New UUIDs inherit neither history nor stops. History and sync reads after commit show parked messages without bodies, even before cleanup; in-flight responses cannot be recalled. Apps older than the oldest supported release get no bodies from the server; existing copies cannot be recalled.

**Cleanup.** Create a durable user-ID-keyed job and hide and invalidate matching membership under ADR-064. A startup and hourly worker uses leases, bounded idempotent batches, progress, retries and count, age and failure alerts without personal data. Per conversation take the shared eligibility barrier where needed, ADR-063 pair lock, user rows in UUID order with `FOR NO KEY UPDATE`, chat counter, member rows, then event counters in UUID order; no device or session rows. Park messages, clear device references, and atomically emit pointer events and outbox wakes. Never unpark them. Preserve sequences, membership and tombstone: peers see “Deleted user” and “Message deleted” and cannot send. Update lists, snapshots and devices.

**Event rollout.** Deploy parked-event readers to all serving instances. Enable deletion only when every app still allowed to sync updates its whole stored history from these events, not just the newest 50 reset messages. From enablement, older apps receive the existing update-required answer instead of syncing. The event specification settles per-message or per-chat events before code. After the first event, roll back only to a server that reads it.

**Removal.** Separately lock the user row with `FOR NO KEY UPDATE`, devices in ID order, then sessions, as for password reset; delete sessions before devices, including push tokens. Remove pending, dead and published outbox work addressed to the user. ADR-059's decision before each provider request refuses deleted accounts and inactive devices; an already decided request cannot be recalled and carries no message content. Let claimed push attempts settle, then delete the account's attempts. Keep counterpart pointer events and wakes. Disable sync and remove related outbox work before pruning the user's events and counter; never make holes in live peers' sequences. For deleted accounts only, this excepts sessions, own events and published outbox rows from ADR-022 and ADR-019 retention; surviving events and published rows retain their 30-day and 7-day schedules. Remove matching data and stops under ADR-063 and ADR-064. Complete the job only after verifying every step and journal/database agreement. The account cannot request status after commit.

**Recovery.** Backups retain pre-deletion data for up to 35 days. Keep an encrypted access-controlled journal outside the restored database until the oldest backup expires. Durably append intent with user ID and time before commit; if that fails, delete nothing. Append the outcome, done or void, after the transaction. A worker completes missing outcomes from the live database; an alarm reports open intents. Tell the person “deleted” only after the outcome is durable; until then say “in progress”. After restore, replay done outcomes idempotently; do nothing for void. Without an outcome, keep the account locked, hidden and unable to sign in, but delete nothing until an operator settles it by the written procedure. Never guess. Service and workers start only after replay verification. Test restore and journal availability; a missing journal requires incident handling.

**Locking and evidence.** Never hold multiple pair locks or wait for one holding a user lock. Test send and match races, concurrent deletion, retries, old and multi-device sync, reused identities, nullable device reads, push races, cursor continuity and restore. Check foreign keys before removal.

## Not decided here

**Before release:** decide cleanup target and deletion experience. Before G8, review parked bodies and journal legally. Memes stays off in released builds until its open decisions are resolved and G7/G8 allow it. Attachments are excluded.

## Consequences

- **Positive:** Preserves attribution.
- **Negative:** Lost provenance; parked bodies; replay.

## Alternatives considered

- **Device tombstones:** retain devices.
- **Hard deletion or synthetic devices:** break history or invent devices.

## Revisit when

Legal or retention changes.

## Related rules

- `docs/governance/01_decision_governance.md` (`DEC-001`, `DEC-011`)
- `docs/governance/09_security_privacy.md` (`SEC-001`, `SEC-037`, `SEC-038`, `SEC-049`)
- `docs/governance/11_operations.md` (`OPS-031`, `OPS-032`, `OPS-033`)
- ADR-015, ADR-022, ADR-034, ADR-053, ADR-056, ADR-059
