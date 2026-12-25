# ADR-061: Keep Unsent Text (Drafts) in the Encrypted Local Database

- **Status:** Accepted (by the project owner, 2026-12-25)
- **Date:** 2026-12-25
- **Deciders:** project owner
- **Supersedes:** ADR-032, only the clause of Decision 2 named under "Chat list" below

## Context

Text that was typed but not sent is kept only in the app's memory and is lost when the app ends. Users of messengers expect to find it again.

ADR-010 describes the local database as a cache of server state plus the queue of pending sends. A draft is neither: the server does not know it and can't give it back. Storing it is a new kind of local data, so it needs a decision (`DEC-001`).

## Decision

**Relay keeps at most one draft per conversation in the signed-in user's existing SQLCipher database, and nowhere else.**

**Storage.** A forward-only migration adds a table `drafts` (`CE-023`). Drafts are encrypted with the same key as messages (`CE-019`, `CE-020`, `SEC-026`). A sync reset does not change them.

**Privacy.** Relay does not send a draft to the server or to other devices, and does not show it in notifications or search. Drafts count as message text for `SEC-001`.

**Durability.** A draft is kept up to the last completed save. Text typed after that can be lost when the app ends. If a save fails, the text stays in the message box and the app says that it is not saved.

**One owner.** For each conversation and account, exactly one owner in the app reads, saves and sends the draft. The engine carries out its commands one after the other and refuses commands of an earlier owner.

**Sending.** Queueing the message and removing the draft are one transaction. The `client_message_id` is chosen before the first attempt and stored with the draft. A send whose result is unknown is repeated with the same id, so ADR-006 prevents a second message.

**Sign-out.** Before the engine reports a sign-out, and before the credentials are cleared, one transaction deletes the drafts and stores a mark for that session. This applies to every sign-out, also a forced or offline one. While the mark exists, late saves of that session are refused. If the same session is opened again after an interruption, its drafts are deleted before any can be read. Each draft also belongs to the session that wrote it and is never shown in another one. If this transaction can't be completed, the sign-out still proceeds.

**Meaning of "removed".** Sending, emptying the box, signing out and a confirmed reset (ADR-043) remove a draft from normal use. This is not a promise of physical erasure. Encrypted remains can stay in SQLite's write-ahead log, in retained copies of a damaged database (ADR-043), in the database file if the sign-out transaction failed, and in a device backup where the platform includes app data. Android backup is excluded; iOS has not been verified.

**Damaged database.** Recovery is unchanged and rescues pending sends (`CE-025`). Drafts may be lost.

**Chat list.** This replaces one clause of ADR-032, Decision 2, first bullet: that the preview is "the newest pending send if one exists, otherwise the newest confirmed message". `last_message_preview` is still computed that way, and a separate field carries the draft's preview. The row shows the draft instead of `last_message_preview` only when the conversation has no unread messages and its newest item is not a failed send. The rest of ADR-032 stays in force, and the order of the list does not change.

The first implementation pull request adds this sentence to `CE-022`: "`relay-storage` also keeps the local-only table `drafts` (ADR-061)." On acceptance, the status line of ADR-032 links here.

## Consequences

- **Positive:** Unsent text survives closing the app and restarting the phone. Repeating an uncertain send can't create a second message. The server learns nothing new.
- **Negative:** Unfinished thoughts are stored on the phone, encrypted, until they are removed. Typing causes regular small writes that share the database with sending. A resync can't restore drafts. Every sign-out gets one more local step. If that step fails and the app also ends before the credentials are cleared, a draft can reappear when the same session is restored. An older app version can't open the migrated database (`CE-024`).

## Alternatives considered

- **Memory only (today):** Simple and leaves no trace, but text is lost whenever the app ends.
- **A file or the platform's preference store:** A second place to encrypt and clear, and no common transaction with `pending_sends`.
- **A `pending_sends` row with its own status:** No new table, but one wrong filter would send unfinished text.
- **Session binding without a sign-out mark:** Simpler, but an interrupted sign-out can restore the same session and show the draft again.
- **Sync through the server:** Text follows the user to other devices, but the server would receive text nobody decided to send.
- **Rescue drafts from a damaged database:** Loses less, but adds work to the recovery that protects pending sends.

## Revisit when

- Drafts should appear on several devices, or contain more than text.
- Losing drafts with a damaged database turns out to matter in practice.
- Saving measurably slows typing or sending.

## Related rules

- `docs/governance/01_decision_governance.md` (`DEC-001`, `DEC-003`, `DEC-004`, `DEC-010`–`DEC-012`)
- `docs/governance/06_client_engine.md` (`CE-008`, `CE-019`–`CE-027`, `CE-035`)
- `docs/governance/07_ui_structure.md` (`UIA-017`), `docs/governance/08_ui_design_and_decisions.md` (`UID-033`, `UID-042`)
- `docs/governance/09_security_privacy.md` (`SEC-001`, `SEC-026`)
- ADR-006, ADR-010, ADR-032, ADR-043
