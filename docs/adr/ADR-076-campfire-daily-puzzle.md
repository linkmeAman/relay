# ADR-076: Campfire, a Daily Puzzle on the Phone

- **Status:** Accepted (owner, 2026-12-31); extended by [ADR-078](ADR-078-nights-and-fireside-question.md) (each daily puzzle has a night, which can add one rule); [ADR-083](ADR-083-campfire-without-an-account.md) (play without an account; partially supersedes the storage rule for guests)
- **Date:** 2026-12-31
- **Deciders:** project owner

## Context

The owner asked for something to play, alone or together, that people come back to. Daily puzzles have the best evidence for that, and they need neither both people online nor notifications, which Relay can't send yet. Board games in turns would stop after a move for the same reason.

## Decision

1. **One puzzle.** Campfire: one fire in every row, column and camp, and no two fires touch. Own name, words and look. Everybody gets the same puzzle on the same calendar day of their phone; practice puzzles have a number.
2. **Made on the phone.** `relay-core` makes the puzzle from its date or number with fixed integer arithmetic. Every puzzle has exactly one solution that can be found without guessing; the maker checks both. Its attempts are limited, and a fixed, checked way out gives a valid puzzle for every date and number. Version 1 of the maker never changes; fixed examples are tests. Another way of making them gets a new version and new names.
3. **Stored on the phone only,** in the user's encrypted database: the cells, the playing time, hints and when it was solved. Nothing goes to the server except a card (ADR-075) the person sends on purpose.
4. **Friendly rules.** No ranking, no lost streak, no reminder to play, no advertising.
5. **Place in the app.** A new feature folder `campfire` (UIA-002 gets this name), a tile on Chats and an entry in the chat. It is in the public app and in the test app.

## Consequences

- **Positive:** works offline and with any server, no running cost, no data about players.
- **Negative:** the maker and its results must be kept for ever; a time can be faked; the puzzle is lost with the phone.

## Alternatives considered

- **6x6 number puzzle:** well known and easy to read aloud, but every app has one.
- **A fixed collection of puzzles:** simple, but it ends, and it makes the app bigger.
- **Word puzzle:** needs a word list for every language and is close to protected products.

## Revisit when

- Fewer people play it than open Reminders after a month, by asking them.
- A second game is wanted.

## Related rules

- `UIA-002`, `UID-007`, `UID-013`, `UID-033`, `CE-023`, `SEC-001`
