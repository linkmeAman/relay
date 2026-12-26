# ADR-070: A First Account Deletion for a Server Only Its Owner Uses

- **Status:** Accepted (by the project owner, 2026-12-26)
- **Date:** 2026-12-26
- **Deciders:** project owner
- **Affects:** ADR-062 (Recovery) for servers that no other person uses

## Context

ADR-062 asks for a journal outside the database, a restore procedure and a quarantine, so that a restored backup can't bring a deleted account back. Today the owner is the only user, no server is public and no backup leaves the machine. That part is more than half of the work and helps nobody yet.

## Decision

Account deletion may be switched on without ADR-062's journal and restore handling only while all of this is true: only the owner uses the server, with accounts of their own; the server is not public; the setting that switches deletion on says so by name.

Everything else in ADR-062 stays: confirmation, the immediate lock-out, hidden messages at once, one notice per chat, cleanup, removal, no way for an app that can't remove old messages to go on syncing.

Restoring a backup from before a deletion brings the account back. The runbook says so and tells the owner to delete it again.

Before any other person gets an account, ADR-062 applies in full: journal, restore drill, backups limited to 35 days. Until then the release notes describe deletion as for testing.

## Consequences

- **Positive:** deletion can be tried and tested soon, with the same rules for messages, phones and locks.
- **Negative:** the journal has to be built before the first invitation.

## Alternatives considered

- **Build the journal and the restore drill first, as ADR-062 says:** the safest order, but nobody but the owner has an account, and no part of deletion could be tried until all of it is there.
- **No account deletion until other people join:** no extra decision, but the hardest part would then be tested for the first time with other people's data.
- **Delete by hand in the database:** quick, but it skips the locks, the notice to the other phone and the clean-up, and it can't be repeated safely.

## Revisit when

- Another person is about to get an account, or the server gets a public address. ADR-062 then applies in full before that happens.
- A backup leaves the owner's machine.

## Related rules

- `docs/governance/01_decision_governance.md` (`DEC-001`)
- `docs/governance/09_security_privacy.md` (`SEC-011`, `SEC-037`, `SEC-038`)
- `docs/governance/11_operations.md` (`OPS-027`, `OPS-031`)
- ADR-062, ADR-065
