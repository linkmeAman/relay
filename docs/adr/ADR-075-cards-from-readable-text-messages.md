# ADR-075: Cards from Readable Text Messages

- **Status:** Accepted (owner, 2026-12-31)
- **Date:** 2026-12-31
- **Deciders:** project owner

## Context

The owner wants people to do more together in a chat: compare a puzzle, share a reminder. The server accepts only `text/plain` messages, and released apps show the body of any message as text. A new content type would need a new server first and would look broken in older apps.

## Decision

1. **A card is an ordinary text message in an exact form.** The body holds readable English sentences and ends with one machine line in square brackets that begins with `relay`, the kind and a version. Sending, order, retry, limits, unread counts, blocking, reporting and deletion are those of any message. The server does not change and does not look at it.
2. **One strict reader.** `relay-core` builds and reads the form. It reads the machine line, builds the whole body again and accepts it only if every byte is the same. Everything else stays text. Unknown kinds and versions stay text.
3. **Kinds in version 1:** a solved puzzle, a reminder for both people, a reminder that is done. A new kind or version needs a pull request with fixed examples as tests; a card that does something without a tap needs a new decision.
4. **Content is not trusted.** Anybody can type the same text. A card shows something or offers it; a reminder is added only by a tap. The one thing that happens by itself: a "done" card marks a reminder as done that this person already has from the same chat, with the same ID and the same text. It can't create or change anything else. A shown time is what the sender says.
5. **Not secret.** An app may leave out a part until later, such as the time of a puzzle the reader hasn't solved. The text is still in the message, for older apps, the terminal client and copying. Reports hold no message text (ADR-072). The app never calls it hidden or secret.
6. **The chat list** shows a short sentence for a card instead of its first characters. This replaces only the first point of ADR-032 Decision 2, and only for cards.

## Consequences

- **Positive:** works with every server and app version, offline and with the existing queue; nothing new to operate.
- **Negative:** older apps show an extra technical line; the English sentences can't be translated in the message itself; the forms are a promise that later versions must keep reading.

## Alternatives considered

- **A new content type:** clean, but every server must be updated first and older apps would show raw data.
- **Server tables for games and reminders:** allows a common state, but needs new endpoints and stores more about people.
- **Plain text without cards:** simplest, but then nobody can tap "Play" or "Add to my reminders".

## Revisit when

- Messages get end-to-end encryption or a second content type.
- A kind needs a state that both people change at the same time.

## Related rules

- `docs/governance/05_protocol.md` (`PRO`), `docs/governance/09_security_privacy.md` (`SEC-001`, `SEC-034`), ADR-032, ADR-063, ADR-072
