# ADR-061: Keep Unsent Text (Drafts) in the Encrypted Local Database

- **Status:** Proposed
- **Date:** 2026-12-25
- **Deciders:** project owner

## Context

Text that was typed but not sent is kept only in the app's memory. It is lost when the app is closed, when the phone ends the app, or when the phone restarts. Users of messengers expect to find it again.

ADR-010 describes the local database as a cache of server state plus the queue of pending sends. A draft is neither: the server does not know it, so nobody can give it back. Keeping it is a new kind of local data and needs its own rules for encryption, removal and failure. `DEC-001` asks for a decision before code is written.

## Decision

**What and where.** `relay-storage` gets one new table, `drafts`, in the existing SQLCipher database of the signed-in user, added by a forward-only migration (`CE-023`). It holds at most one row per conversation: conversation id, session id, text, a revision number and the time of the last change. It has no foreign key, so replacing the synced data (`sync.reset_required`) does not touch drafts. No other file, preference store or platform state holds a draft.

**Encryption.** Drafts are protected exactly like messages: SQLCipher, with the key in Keychain or Android Keystore (`CE-019`, `CE-020`, `SEC-026`). There is no new key and no new cryptography.

**Never leaves the phone.** A draft is not sent to the server, not synced to other devices, and not part of notifications. It leaves the phone only when the user sends it as a message. Drafts count as message text for `SEC-001`: they never appear in logs, traces, metrics, error texts or debug output. Only the message box and the chat list read them; search and other features do not.

**Writing.** The app saves while the user types, and at once when the chat is left or the app goes to the background. While the storage works, a forced close, crash or power loss loses at most about the last three seconds of typing. Text up to 64 KiB is saved, which is more than the 8 KiB that can be sent, so a text that is still too long is not cut. Text with only whitespace is not a draft.

**Sending.** Putting the message into `pending_sends` and emptying the draft happen in one transaction. After any interruption the saved text is therefore either still a draft or a queued message, never both and never neither. The engine orders the writes with the revision number: a late, older save is ignored and cannot bring sent text back. The emptied row keeps only its number, no text.

**Removal.** A draft is removed when it is sent, when the user empties the box, at every sign-out (also one forced from elsewhere) and by a confirmed reset (ADR-043). Each row is bound to the session that wrote it. Rows of an earlier session are never shown and are deleted when the database is next opened. So a sign-out that was interrupted cannot bring drafts back, not even for the same user. If the app ends during the sign-out and nobody signs in again, the encrypted row stays in the file but is not shown.

**Failures.**
- If a save fails, for example because the storage is full, the text stays in the box, the app says that it is not saved, and it tries again.
- If the database is damaged, recovery copies the drafts it can read. That is an attempt only: drafts never block, delay or change the recovery of pending sends (`CE-025`), and a lost draft is no reason to keep damaged files. A damaged copy that is kept for other reasons (ADR-043) may still contain encrypted drafts; they are not shown.
- An older app version refuses the newer database and changes nothing (`CE-024`).

**Rule texts** changed with the first implementation pull request: `CE-022` gets the sentence "`relay-storage` also keeps the local-only table `drafts` (ADR-061)."; `CE-025` gets the sentence "Recovery SHOULD also copy readable `drafts` rows, and a failure to do so MUST NOT affect `pending_sends` (ADR-061)."

This adds to ADR-010 and ADR-032 and changes none of their rules. The chat list may get an additional preview field for the draft.

## Consequences

- **Positive:** Unsent text survives closing the app, a crash and a restart. It can be neither sent twice nor lost by an interruption while sending. The server learns nothing new.
- **Negative:** Unfinished thoughts are now stored, encrypted, on the phone until they are sent or removed. Typing causes small regular writes. The database holds more data that no resync can restore. After the update, an older app version can't open the database, as with every migration. Drafts differ between a user's devices.

## Alternatives considered

- **Memory only (today):** Simple and leaves no trace, but the text is lost whenever the phone ends the app.
- **A file or the platform's preference store:** A second place to encrypt, clear and recover, no common transaction with `pending_sends`, and against `UID-033`.
- **A draft as a `pending_sends` row with its own status:** One table less, but one mistake in a filter would send unfinished text.
- **The existing `settings` table:** No migration, but message text would sit among technical values, without its own rules for removal and order.
- **Sync drafts through the server:** Text follows the user to other devices, but the server would receive text that nobody decided to send.
- **Keep drafts after sign-out:** Friendlier after a forced sign-out, but private text would wait on a phone that may have changed hands, and the sign-out dialog says that unsent text is removed.

## Revisit when

- Drafts are to appear on several devices, or end-to-end encryption (ADR-013) makes syncing them possible without the server reading them.
- Drafts get more than text, for example attachments or a reply reference.
- Group conversations, an app lock or a second visible chat beside the list are added.
- Measurements on a slow phone show that saving disturbs typing.

## Related rules

- `docs/governance/01_decision_governance.md` (`DEC-001`, `DEC-003`, `DEC-004`, `DEC-011`)
- `docs/governance/06_client_engine.md` (`CE-004`, `CE-008`, `CE-019`–`CE-027`)
- `docs/governance/07_ui_structure.md` (`UIA-017`, `UIA-027`), `docs/governance/08_ui_design_and_decisions.md` (`UID-033`, `UID-042`, `UID-043`)
- `docs/governance/09_security_privacy.md` (`SEC-001`, `SEC-026`, `SEC-046`)
- `docs/governance/10_testing_quality.md` (`TST-014`)
- ADR-010, ADR-022, ADR-032, ADR-043
