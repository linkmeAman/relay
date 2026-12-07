# ADR-022: Parked Message and Account Deletion

- **Status:** Accepted
- **Date:** 2026-12-07
- **Deciders:** project owner

## Context

`ADR-019` (`prj-docs/02_architecture_and_decisions.md:269`) proposed clearing deleted message bodies, tombstoning them, and purging them after 30 days, alongside hard-deleting user data within 30 days on account deletion while leaving Open Question 2 (`prj-docs/01_project_plan.md:250`, how counterpart history treats a deleted user's sent messages) unresolved.

At Gate `G0` sign-off (`2026-12-07`), the project owner resolved Open Question 2 with **parked deletion**. This ADR supersedes `ADR-019`'s `"Deleted messages"` and `"Account deletion"` rows ONLY. All other `ADR-019` retention rows (`user_events` 30 days, published outbox rows 7 days, revoked/expired sessions 30 days, and backups 35 days) carry over unchanged and remain retained from `ADR-019`.

## Decision

Adopt **parked deletion** for message and account deletion:

- **Message deletion:** Deleting a message hides it for everyone (clients display the placeholder `"Message deleted"`); the message body stays server-side, encrypted at rest, and is never auto-purged; the sender can un-park (restore) it.
- **Account deletion:** Removes credentials, sessions, devices, and push tokens, keeps the `users` row as a tombstone (releasing the handle and displaying `"Deleted user"`), and parks the user's sent messages; counterparts see them from `"Deleted user"`.
- **Privacy review:** Privacy-law (GDPR erasure) review is a Gate `G8` item before any public non-tester release.

### Retention and deletion schedule (superseding ADR-019 deletion rows only)

| Data | Policy | Source |
|---|---|---|
| Messages | Until deleted (parked) by a participant or account deletion | `ADR-022` |
| Deleted messages | Parked (`parked_at` set, `messages.body` preserved server-side encrypted at rest, never auto-purged; sender-only un-park/restore clears `parked_at`; clients render `"Message deleted"`) | `ADR-022` (supersedes `ADR-019`) |
| `user_events` | 30 days | Retained from `ADR-019` |
| Published outbox rows | 7 days | Retained from `ADR-019` |
| Revoked/expired sessions | 30 days | Retained from `ADR-019` |
| Backups | 35 days | Retained from `ADR-019` |
| Account deletion | Credentials, sessions, devices, and push tokens removed; `users` row kept as a tombstone (handle released, display `"Deleted user"`); sent messages parked (GDPR/erasure review required before `G8`) | `ADR-022` (supersedes `ADR-019`) |

### Architectural consequences

- **Data model (messaging migration):** `messages.body` is NOT cleared on delete. Replace `deleted_at` semantics on `messages` with `parked_at timestamptz` (+ `parked_by uuid`) semantics; sender-only restore clears `parked_at` (and `parked_by`). Schema changes land with the messaging migration, not at `G0`.
- **Protocol:** New additive event types `message.parked` and `message.restored` (`PRO-013`) replace `message.deleted`; clients show the `"Message deleted"` placeholder for parked messages.
- **Security and audit:** Parked message bodies remain encrypted at rest and are excluded from logs and analytics (`SEC-001`, `SEC-049`); restore is sender-only and audited (`SEC-049`).

## Consequences

- **Positive:** Resolves Open Question 2 at `G0`; enables sender-only recovery of deleted messages; preserves counterpart thread continuity with explicit `"Message deleted"` and `"Deleted user"` attribution; eliminates message tombstone purge jobs while keeping `ADR-019` bounded cleanup jobs (`user_events`, outbox, sessions, backups).
- **Negative:** Parked message bodies and tombstoned `users` rows persist server-side without automatic time-based purge; requires `parked_at`/`parked_by` state, sender-only restore authorization and audit logging, `message.parked`/`message.restored` protocol events, and formal GDPR/erasure legal review before `G8` (`REL-048`).

## Alternatives considered

- **Hard delete (`ADR-019`):** Clearing `messages.body` on delete, tombstoning and purging after 30 days, and hard-deleting user data within 30 days. Not chosen because it makes accidental message deletion irreversible and leaves counterpart history semantics unresolved.
- **Delete-for-me:** Hiding a deleted message only for the deleting participant while leaving it visible to the other party. Not chosen because the owner requires message deletion to hide content for everyone (`"Message deleted"` placeholder) while allowing sender-only restore.

## Revisit when

- Before Gate `G8` (public non-tester release), during the mandatory GDPR/erasure legal review (`REL-048`), if legal counsel requires hard erasure or cryptographic shredding for parked message bodies or tombstoned `users` rows; or
- When `ADR-013` E2EE posture is re-evaluated (`DEC-025`, `REL-045`), if end-to-end encryption changes server-side message retention or restore capabilities.

## Related rules

- `docs/governance/01_decision_governance.md` (`DEC-017`, `DEC-024`)
- `docs/governance/04_backend.md` (`BE-048`, `BE-049`)
- `docs/governance/05_protocol.md` (`PRO-013`, `PRO-014`)
- `docs/governance/08_ui_design_and_decisions.md` (`UID-026`)
- `docs/governance/09_security_privacy.md` (`SEC-037`, `SEC-038`, `SEC-049`)
- `docs/governance/11_operations.md` (`OPS-031`, `OPS-032`, `OPS-033`)
- `docs/governance/12_release_gates.md` (`REL-006`, `REL-041`, `REL-048`)
