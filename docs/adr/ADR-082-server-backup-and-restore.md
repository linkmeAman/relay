# ADR-082: Server backup and restore

- **Status:** Accepted (project owner, 2027-01-01, by delegation; see Deciders)
- **Date:** 2027-01-01
- **Deciders:** project owner. The owner delegated such decisions on 2026-12-31: "Ask the codex account for decisions which are most logical." Both reviewers named there voted for this record, with the changes that are worked in.

## Context

Stage 1 does not meet ADR-020's five-minute RPO and has not shown that it meets the one-hour RTO.
The G7 release gate and ADR-020 stay unchanged; a dump and drill do not unblock release.
OPS-027 and OPS-028 still require continuous WAL, periodic bases and the recovery targets.
Any waiver is a separate owner decision.

The Mac can fetch when awake, but cannot protect changes since the last copy.
PostgreSQL holds accounts, messages and picture bytes; settings and token keys are separate files.
The Compose PostgreSQL version is for development; inventory production databases, extensions, platform, space and network.

## Decision

### Stage 1: logical copies

The Mac starts a restricted, host-key-verified SSH connection when available.
The server runs `pg_dump` in custom format, dumps globals, and captures the settings separately.
The token keys are never copied: a restore ends every session anyway, and a key that was replaced or
removed after the copy must not work again. The restore makes a new key.
Encrypt each item on the server with `age` to a public recipient before sending it.
Termux follows the same rule: if a compatible `age` is unavailable, stop and report failure;
never fall back to sending plaintext. Check its sleep, reboot and package behavior in a drill.
Inventory databases and extensions first; fail closed if any required scope is unsupported.
Record the database version, extensions, server release, and capture start time without secrets. Copy the settings each time;
if they change while a copy is made, that copy doesn't count.
Make a copy once a day, or at the next wake if the time was missed. Only one run at a time.
Protect both ends, use a restricted server account, and keep secrets out of logs and arguments.

Create the age identity on a trusted device; keep two protected offline copies in separate locations.
Put only the public recipient on the server and Mac. Losing the identity loses the copies.
On the Mac, write to a protected temporary directory. Check every dump, encryption and SSH exit,
the expected item list and ciphertext integrity; publish the complete set atomically only on success.
A good copy is a complete, successfully captured and integrity-checked set published off-host.
It is not proof of a successful restore: the Mac can't decrypt it, only a drill proves that. A partial set is never counted or used as the latest copy.
Keep the previous good copy on failure. Status reports the capture start time and its age, the last
success and failure; it must not present a later completion time as the recovery point.

Enforce the 35-day backup schedule from ADR-022, including failed partial files. Report cleanup failures; do not silently delete good copies
early to hide a failed backup. A sleeping Mac can miss runs and cannot monitor overnight.
A Mac that is off can't delete either: a copy then outlives the 35 days until the next wake, where the
clean-up runs before anything else. So stage 1 may only be used while account deletion and Memes are off
on that server. Expiry that doesn't depend on the Mac is a condition for stage 3 and for switching either on.

Keep account deletion disabled in stage 1. Before relying on a restore, establish whether earlier
deletions exist. A restore can resurrect an account: keep access and workers off until the owner
reconciles known prior deletions under ADR-070, including deleting the owner's restored account again:
for that, deletion is switched on in the isolated server and off again before access opens.
If history cannot be established or reconciled, do not open service. An off-host copy triggers the
ADR-070 revisit; it does not by itself cancel the owner-only exception. Before another person gets
an account, ADR-062's full journal and restore rules apply. The same holds for Memes: with Memes on, a
restore can bring back somebody who left or started again. Before service opens, apply ADR-064's replay
of those; if that history is missing, stay closed.

Before service opens, the restore command changes the restored database in one transaction; if it
fails, the server stays closed:
- It ends every session, clears push registrations, uses up every open email code and gives each living
  account a password hash nobody knows the password of. Otherwise a password changed or a device removed
  after the copy would work again. Everyone opens the account again with a code sent by email.
- It sets every living person's event counter, also where none exists yet, to one new value: the current
  time in microseconds since 1970, and at least 1,000,000,000 above the value of the last restore, which is
  kept beside the copies. It stops if the clock is before the start of the copy, if the record of earlier
  restores can't be read, or if less than half of the signed 64-bit range would be left. Real event numbers
  are far too small to come near it. So every phone is more than `RESET_THRESHOLD` behind and loads its
  chats anew, v0.3.0 included, without a change to the protocol.
- It removes waiting push work and wake-ups of the outbox; the new load replaces them.

What people lose, and the runbook says so: messages since the copy; on the phone also drafts and the list of
saved messages, because everyone is signed out. Messages that wait to be sent and reminders stay; a message
that the server took after the copy can arrive twice, and one in a chat that began after the copy can't be
sent or seen any more, because that chat is gone. Numbers of messages inside a chat are given out again,
because a jump there would look like missing messages. So a new message can look already read on a phone that
had read a lost one with the same number. That is accepted for stage 1.

Restore only into an empty, isolated, compatible PostgreSQL environment. Restore globals, the
database and settings, and make new signing keys; keep external access and workers off. Check the schema and
picture bytes, then start a compatible service in isolation and check a safe test message before
opening access. A failed or incomplete restore stays closed. Use generated keys and throwaway data
for automated drills; the owner records the recovery point and elapsed time in a timed drill before
release and at least quarterly. A passed drill does not establish a one-hour RTO.

### Later stages

Stage 2 adds periodic base backups, continuous WAL and an independently tested WAL-lag alarm.
Choose an available off-host destination and alarm route; a sleeping Mac alone is insufficient.
Test the actual base format, tablespaces, manifest and streamed WAL layout on both ends. Archive
success requires durable storage; retry the same plaintext WAL safely and reject conflicts despite
different ciphertext. Failed archiving retains WAL and can fill the primary disk; alert and plan
capacity. Verify the full WAL chain and application recovery on a compatible platform, not just the
base or PostgreSQL major. Test Termux and recovery architecture instead of assuming portability.
Measure RPO and RTO; an alert alone proves neither. G7 still needs its full evidence.

Stage 3 adds ADR-062's encrypted deletion journal before deletion is offered to others. Persist intent
before commit, reconcile outcomes and verify replay before service or workers start. Retain entries
until the oldest affected backup expires; missing or uncertain history blocks opening.

## Follow-up PRs

Use three PRs of about 400 lines each. Follow the Python script style in
`scripts/cutover-rehearsal.py`; reuse `scripts/isolated_stack.py` and its tests where applicable.
1. Add `scripts/backup-server.py` and `scripts/test_backup_server.py`: inventory, encrypted fetch,
   atomic publication and retention. Test generated keys, interrupted processes and age boundaries.
2. Add `scripts/restore-server.py`, `scripts/test_restore_server.py` and
   `docs/runbooks/server-backup-restore.md`: isolated restore and drill. Test missing or corrupt
   items and failed restore, including globals, pictures and settings with throwaway data.
   Also: old password, session and email code refused; reset by email works; a phone ahead of, equal to
   and behind the copy loads anew, also after new events and after a second restore of the same copy; a
   wrong clock; an account without a counter; a waiting message survives; no old notification is sent; a failure rolls back.
3. Add `scripts/relay-backup.plist`, `scripts/backup-status.py` and `scripts/test_backup_status.py`; document
   installation in the runbook. Test failure reporting and wake/catch-up behavior.

The proposed interfaces below are implemented by those PRs, not available yet:
1. Create an age identity, make two protected offline copies, configure its public recipient and
   verify the restricted SSH account and host key using the runbook.
2. Run `python3 scripts/backup-server.py` and `python3 scripts/backup-status.py` on the Mac.
3. Run `python3 scripts/restore-server.py --drill` against an isolated empty instance; record the
   recovery point and elapsed time. Install launchd as documented, wake the Mac and check status.

## Consequences

- **Positive:** A tested off-host dump can recover data through its last capture point.
- **Negative:** Sleep, transfer failure, lost keys or untested recovery can prevent recovery. Changes after
  the dump are lost; host compromise or loss of both locations is not covered.

## Alternatives considered

- **Server push:** Needs the Mac awake too and gives the server more access to backup storage.
- **Continuous WAL first:** Better recovery point, but needs an available destination and tested alarm.

## Revisit when

Before another person gets an account, the host changes, or continuous backup is ready.

## Related rules

- `DEC-001`, `DEC-003`, `SEC-001`, `OPS-011`, `OPS-027`–`OPS-031`, `REL-001`; ADR-020, ADR-022, ADR-062, ADR-070.
