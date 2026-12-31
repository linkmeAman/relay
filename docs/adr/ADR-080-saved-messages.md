# ADR-080: Saved messages on the own phone

- **Status:** Accepted (project owner, 2026-12-31, by delegation; see Deciders)
- **Date:** 2026-12-31
- **Deciders:** project owner. Asked whether to accept this record, the owner answered: "Ask the codex account for decisions which are most logical." Both reviewers named there accepted it independently, with the changes that are worked in.

## Context

People write things in a chat that are needed later: a title, an address, a recipe. Relay can't find them again except by scrolling. "Bookmarks" is among the most wanted requests of a comparable private messenger (214 likes, sixth of all, read 2026-12-31). That is a sign of demand, not a proof for Relay.

## Decision

1. A long press on a text message offers **Save**, on a saved one **Remove from saved**. Own and received messages, also offline, as soon as the message has reached the server; one that is still waiting or has failed can't be saved yet. Saving sends nothing and tells nobody. Opening a message whose surroundings aren't on the phone may ask the server for history, like scrolling does.
2. The page **Saved messages** lists them, newest saved first, with search and a filter by person. It is reached from You and from the info page of a chat, where it is filtered to that chat. Search looks only at messages that are on the phone and not parked, inside the encrypted database and without a readable index. A tap opens the message in its chat from the history on the phone. A saved message has a small bookmark beside its time.
3. The encrypted database of the engine keeps only the conversation, the message and the time of saving, not a second copy of the text. The body of a parked message (ADR-022) is never shown; its entry comes back only after the message is restored. An entry whose message isn't on the phone is named as unavailable and counted; it can be removed, and online the page offers to load the history of its chat until the message is there. Offline, the page may be behind. Blocking somebody removes nothing.
4. At most 500, including those that can't be shown. When full, the app says so; nothing is dropped silently.
5. Saved messages belong to the signed-in session and aren't sent to other devices. Signing out removes them from use with the same clean-up and the same protection against late writes as unsent text (ADR-061), including its limits: signing out goes on if the clean-up fails, and remains can stay in the encrypted file or a backup of it. A reset of the sync keeps them; a rebuilt database loses them. The page says that they are only on this phone and that signing out removes them.
6. Message texts and search words never appear in logs, traces or metrics (SEC-001).
7. No server change.

## Consequences

- **Positive:** useful alone and offline; no message in the chat; what somebody saves isn't sent anywhere.
- **Negative:** a new phone starts empty. One migration of the local database, and opening an old message needs a new way to load a chat around it.

## Alternatives considered

- **A copy of the text:** would outlive the message when that is parked.
- **Saving on the server:** the server would learn what matters to a person.
- **A shared list in a chat:** ten ticks in a shop are ten messages, and lost messages make it hard to trust.
- **A wheel that decides for two people:** no sign of lasting demand, and one more card form that can never change; not now.

## Revisit when

People lose saved messages with a new phone, or backups of the local database exist.

## Related rules

- `docs/governance/01_decision_governance.md` (`DEC-001`, `DEC-003`), `docs/adr/ADR-022-parked-deletion.md`, `docs/adr/ADR-061-drafts-in-the-local-database.md`
