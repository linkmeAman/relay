# ADR-083: Campfire without an account

- **Status:** Accepted (owner, 2027-01-01, in chat: play without an account, and save the progress by signing in if one wants to)
- **Date:** 2027-01-01
- **Deciders:** project owner

## Context

Campfire is made on the phone, but ADR-076 stores progress in an account's database. On 2027-01-01 the owner said people can play without login and save their progress if they wish.

## Decision

This changes ADR-076's storage rule to allow a separate guest database and copying into an account's database on the same phone; its other decisions stay.

1. **Play.** Without an account, open today's puzzle, practice, help, all four nights and hints. Chats, the Fireside Question and sending a share need an account; show “Sign in to share”. There are no guest reminders in 0.4.1.
2. **On this phone.** Keep guest progress in a separate encrypted SQLCipher database with its own key in the phone's secure storage. It holds only puzzle cells, times, hints and dates, not names, messages or account IDs. Make no account and start no network for guest play.
3. **Take progress along.** After an interactive sign-in or sign-up, if the guest database has progress the account does not, ask once. Never ask on a restored session or copy without a yes for the named account; ask anew for every account. “Not now” is fine; offer the same action in Campfire with confirmation. The title is “Save guest progress to @name?” Explain that anyone using this phone may have played these puzzles, and that progress stays on this phone and does not come back on a new phone. Buttons: “Save progress” and “Not now”.
   For the same puzzle, solved beats unsolved; if both are solved, keep the earlier solve with its board and time (the account's on a tie). If neither is solved, keep the later change (the account's on a tie). Keep the higher hint count and later change time; never add playing times, and count a day once. Bind consent to the account and session, and stop if either changes. Copy a consistent guest snapshot in one transaction in the account's database, without racing play; failure changes nothing and can be retried, and repeating the same copy changes nothing. Keep the guest copy, playable after sign-out; sign-in, sign-out and account deletion do not clear it. Tell people at entry that anyone using guest play on this phone can see it.
4. **Clear.** “Clear guest progress” asks first, then removes the guest database and key; report failures. It does not touch account progress. App or app-data removal also removes local progress. Do not promise physical erasure or server recovery.
5. **Entry.** Offer guest play on Welcome, Sign in and the page shown when a saved session cannot be restored, without asking for a server or clearing credentials. Valid puzzle links open guest play when signed out. The required-update page keeps priority.
6. **Recovery.** Follow CE-025 and ADR-043: corruption or a failed migration opens a fresh guest database unless recovery must stop; tell the player once that earlier progress could not be read. There are no pending sends and no server to resync. A newer schema or wrong or unreadable key replaces nothing; show an error with Retry and Clear, with confirmation before clearing.

Generated bridge files are made by the normal generator, never edited by hand (WF-026, WF-033).

## Consequences

- **Positive:** Play and progress survive offline restarts; a player can copy guest progress to an account on this phone.
- **Negative:** Guest progress is shared on the phone; neither copy can be restored from Relay. Damage, phone loss or clearing can lose local progress.

## Alternatives considered

- **No saved progress:** Closing the app loses work.
- **Plaintext guest store:** Exposes progress on disk.
- **Keep apart for ever:** Players cannot take guest progress into an account.
- **Add automatically at sign-in:** May copy someone else's progress without consent.
- **On the server now:** Needs a separate decision to change ADR-076's rule that keeps players' data off the server.

## Revisit when

Decide next whether to put progress on the server so it can come back on a new phone; ADR-076 keeps players' data off the server. Also revisit if guest reminders are wanted.

## Related rules

- `DEC-001`, `DEC-003`, `DEC-009`, `DEC-012`, `CE-019`, `CE-020`, `CE-024`, `CE-025`, `SEC-026`, `WF-026`, `WF-033`; ADR-043, ADR-076, ADR-078.
