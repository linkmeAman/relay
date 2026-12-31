# ADR-078: Nights and the Fireside Question

- **Status:** Accepted (owner, 2026-12-31)
- **Date:** 2026-12-31
- **Deciders:** project owner

## Context

The owner wants Campfire to be unpredictable and to give two people something new to do together. One kind of puzzle becomes routine, and comparing times is not much of a conversation. The first version of the puzzle maker and the card forms can't change after their release (ADR-075, ADR-076), so this is decided before it.

## Decision

1. **Nights.** The daily puzzle has one of four nights: clear; rain (no fire on a wet square); wind (no two fires on one line of the wind); smoke (exactly one fire next to each smoking square, corners count, and none on it). Every four days bring all four in a changing order, never the same on two days in a row. If a puzzle with its night can't be made, the day is clear; the check until 2199 shows that this never happens. The rules of ADR-076 stay; the night adds one. Practice puzzles are always clear.
2. **Still fair.** With its night, every puzzle has exactly one solution that can be found without guessing; without the night it would have more, except on a clear night. This is part of version 1 of the maker, and every day until the end of 2199 is checked before the release.
3. **Surprise, not secret.** The app doesn't tell the night before the puzzle is opened. Who reads the code can work it out.
4. **Fireside question.** One question with two choices for every day from 2026-01-01 to 2199-12-31, from a fixed list of 100 harmless ones that starts again after 100 days. In a chat, one person taps an answer; it is sent as a card (ADR-075). The other person answers too and then sees both. The first answer of each person counts, and the app refuses a second own one. Who has answered is read from the messages of the chat; nothing else is stored, counted or sent. The answer itself is an ordinary message and passes the server like every other.
5. **No pressure.** No new score, and no streak, reminder or notification for either. Time, hints and the solved days of the week stay as ADR-076 has them.

## Consequences

- **Positive:** every day is different; a reason to write to each other that takes one tap; no change of the server and no new kind of data on it.
- **Negative:** four rules to learn instead of one; the maker, the order and the list must be kept for ever; the question exists in English only; the answer stands in the message, so an older app shows it before one has answered. There is no proof yet that people come back because of it.

## Alternatives considered

- **One clue a day on the same puzzle:** simpler, but it stays the same puzzle.
- **Sending each other a suggested fire:** helps with one puzzle only and gives away the solution.
- **Guessing the other's answer:** playful for close friends, but one more tap and a test for others.

## Revisit when

- People find a night unfair or skip it.
- Pairs have seen the list twice, or Relay gets another language.

## Related rules

- `UIA-002`, `UID-008`, `UID-011`, `UID-013`, `CE-023`, `SEC-001`, ADR-075, ADR-076
