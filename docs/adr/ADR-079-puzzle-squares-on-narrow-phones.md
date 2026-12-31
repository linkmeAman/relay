# ADR-079: Puzzle squares on narrow phones may be smaller than 48 dp

- **Status:** Accepted (owner, 2026-12-31)
- **Date:** 2026-12-31
- **Deciders:** project owner

## Context

UID-008 asks for 48×48 dp for every control. A Campfire board (ADR-076) has 6, 7 or 8 squares in a row. Eight squares of 48 dp need 384 dp and seven need 336 dp, so they don't fit on phones 360 dp or 320 dp wide. In this puzzle every row, column and camp counts, so the whole width of the board has to be in sight.

## Decision

1. The squares of a Campfire board are at least 48 dp wherever the page is wide enough.
2. Where it isn't, the board takes the whole width of the page except a small edge, and its squares may be smaller than 48 dp: 44 dp with eight squares on 360 dp, about 45 dp with seven and 39 dp with eight on 320 dp. No square is smaller than that on a phone at least 320 dp wide.
3. This holds only while a wrong tap can be taken back with one tap on Undo, and each square can be reached and named by a screen reader.
4. Every other control keeps 48×48 dp. UID-008 names this exception.

## Consequences

- **Positive:** the whole board is in sight on every phone; the puzzles are the same for everybody.
- **Negative:** on narrow phones a neighbouring square is hit more easily.

## Alternatives considered

- **48 dp and a board that scrolls sideways:** never the whole row in sight, and a swipe could be taken for a tap.
- **No boards with eight squares on narrow phones:** then not everybody has the same daily puzzle, and times could not be compared.

## Revisit when

People report wrong taps on narrow phones, or another game needs small squares.

## Related rules

- `docs/governance/08_ui_design_and_decisions.md` (`UID-008`), `docs/governance/01_decision_governance.md` (`DEC-001`)
