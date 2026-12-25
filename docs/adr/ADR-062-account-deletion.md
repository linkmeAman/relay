# ADR-062: Account Deletion with Parked History

- **Status:** Accepted (by the project owner, 2026-12-25)
- **Date:** 2026-12-25
- **Deciders:** project owner

## Context

ADR-022 removes credentials and devices, retains a tombstone and parks messages; the schema requires sender devices and credentials. This applies to ordinary chats without Memes; encrypted bodies remain, without a legal erasure promise.

## Decision

**Compatibility.** A migration makes the sender device nullable, keeping its foreign key; only account deletion may clear it, and only for that sender's messages. Email and password hash become nullable, with a check requiring both for every user who is not deleted, verified or not, and neither for deleted users. Keep case-insensitive email uniqueness and the partial live-handle index. Replace the deleted handle with a non-identifying, valid placeholder and never resolve deleted users by handle or email. Historical membership uses the immutable user UUID. Deploy null-tolerant readers first, auditing joins, authorization and serializers. Test the oldest supported client; use a compatible snapshot or reset, or hold deletion until clients can safely show tombstones and parked messages.

**Immediate action.** Require explicit authenticated confirmation. Under the eligibility barrier of ADR-065 and then the user lock, mark the user deleted, clear email, password and verification, replace the handle, invalidate credentials and all session families, and delete email codes and legacy tokens. Every request, refresh and socket path, including existing access tokens, must reject the deleted account. Close sockets and invalidate caches after commit, with durable retry and bounded propagation. New writes and sign-ins recheck the tombstone under the user lock. Email and handle become reusable only at commit; unique indexes and safe retries handle races. New accounts have new UUIDs and inherit neither history nor stops. History and sync reads that begin after commit show the sender's messages as parked and never return their bodies, even before cleanup; responses already in flight and copies already on other devices cannot be recalled. Disable incompatible old-client access.

**Cleanup.** The transaction creates a durable deletion job keyed by user ID and hides and invalidates matching membership under ADR-064. An hourly startup and periodic worker uses leases, bounded idempotent batches, progress and retries, with count, age and failure alerts without personal data. For each conversation it takes the ADR-063 pair lock, relevant user locks in UUID order, chat counter, then event counters in UUID order; it parks sent messages, clears their device references, and atomically emits supported pointer events and outbox wakes. Never unpark a deleted user's messages. Preserve sequences, membership and tombstone: peers see “Deleted user” and “Message deleted” and cannot send. Update lists, snapshots and synced devices.

**Removal.** Lock the user’s devices in ID order, then their sessions; delete sessions before devices, including push tokens, and remove push attempts and all pending, claimed, dead and published outbox work addressed to the deleted user. Recheck account and device immediately before push handoff; handed-off pushes cannot be recalled and contain no sensitive content. Keep counterpart pointer events and wakes, resolving tombstoned state. Only after disabling sync and removing related outbox work, prune the deleted user's events and counter; never make holes in a live peer's sequence. Surviving events and published outbox rows retain their 30-day and 7-day schedules. Remove matching data and both-direction stops under ADR-063 and ADR-064. Worker runs are idempotent. Complete the job only after verifying every step and agreement between journal and database. After commit, refuse every request from the deleted account; it cannot ask for a pending status.

**Recovery.** Backups can retain pre-deletion data for 35 days. Keep an encrypted access-controlled deletion journal outside the restored database until the oldest recoverable backup expires. Durably append a deletion intent with user ID and time before the database deletion commits; if the append fails, fail the request and delete nothing. Reconcile an intent without a committed deletion by checking the database, then carrying it out or marking it void; never guess. After a restore, replay every valid intent idempotently and verify it before service or workers start. Test restore and journal availability; a missing journal requires incident handling.

**Locking and evidence.** Never hold multiple pair locks or wait for one while holding a user lock. Test send and match races in both orders, concurrent deletion, crash retries, old and multi-device sync, reused identities, nullable device reads, push races, cursor continuity and restore. Check identity and matching foreign keys before device removal.

## Not decided here

**Before release:** decide the cleanup completion target and deletion experience. Before G8, obtain legal review of indefinitely parked bodies and the recovery journal. Memes stays switched off in every released build until its open decisions are resolved and G7/G8 allow it. Attachments are outside these decisions.

## Consequences

- **Positive:** Credentials and devices are removed without breaking historical attribution or event order.
- **Negative:** Device provenance is lost, bodies remain parked, and recovery requires journal replay.

## Alternatives considered

- **Device tombstones:** preserve the foreign key but fail to remove devices.
- **Hard deletion or synthetic devices:** breaks history or invents a device; neither follows ADR-022.

## Revisit when

Legal review, end-to-end encryption or backup policy calls for a different retention model.

## Related rules

- `docs/governance/01_decision_governance.md` (`DEC-001`, `DEC-011`)
- `docs/governance/09_security_privacy.md` (`SEC-001`, `SEC-037`, `SEC-038`, `SEC-049`)
- `docs/governance/11_operations.md` (`OPS-031`, `OPS-032`, `OPS-033`)
- ADR-015, ADR-022, ADR-034, ADR-053, ADR-056, ADR-059
