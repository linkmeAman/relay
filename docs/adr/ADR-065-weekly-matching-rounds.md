# ADR-065: Weekly Matching Rounds

- **Status:** Accepted (by the project owner, 2026-12-25)
- **Date:** 2026-12-25
- **Deciders:** project owner

## Context

Taste matching is unproven. Half of introductions are random to test it.

## Decision

**Eligibility.** Use a pure, versioned Rust taste engine in the existing server and database; exclude messages, reply timing and personality scores. Active opted-in adults need 20 answers; exclude paused, suspended and deleted people. Require compatible city, intent and language; exclude stops, previous introductions and chats. Require 20 shared answers and three shared likes. Skips and withdrawn cards are none. Score one fixed deck, never personal cards.

**Round.** The engine uses no floats. Store the seed, engine version and snapshot so results are reproducible; the [engine specification](../design/taste-engine-v1.md) defines the arithmetic and procedure. Half the trial is random and groups pair only within themselves. Give waiting people priority, without a guarantee.

**Presentation.** Present groups identically; disclose random assignment on joining. Show both people the same three shared likes selected by the engine. Never return score, percentage, dislike, other answer or identity before match; keep group and score server-side.

**Atomicity.** Durably reserve round number, seed, snapshot and version; resume after crashes. A fenced lease prevents concurrent writers. Commit introductions, waits and completion in one transaction, unique by `(round,user)` and unordered pair; committed retries do nothing. Compute outside the required eligibility barrier. Every eligibility change, including join, pause, leave, suspension, stops and account deletion, takes it in shared mode; saving a round takes it exclusively. Under the barrier compare membership generation and recheck every pair; a changed generation requires rechecking and dropping invalid pairs, incrementing both waits. No pair locks are needed when saving the round. Test the barrier before enabling rounds. Never expose partial rounds.

**Match.** Rounds close after six days. Show only one’s answer; retain cards despite the other’s pause, block or leave. Recheck replies; return `matched:false` when matching is impossible. On mutual interest take the eligibility barrier in shared mode, then the ADR-063 pair lock and ordered user locks; recheck memberships, stops, expiry and answers. Atomically create one unique match and reuse an existing ordinary chat or create one. Write ADR-015 `conversation.created` events and outbox wakes only when a chat is created. Reuse chats appearing after selection; refresh match details separately. Alerts need a separate ADR extending ADR-059; no new chat type.

**Isolation.** `RELAY_MATCHING` defaults off; all matching routes except status return `403 matching_unavailable` when off. Use a small separate database pool, bounded acquisition, statement/job timeouts and independent picture limits. Switching off stops rounds and writes, preserving chat and safety. Prototype: `relay-server matching-round`; schedule after release gates. Test golden vectors, restart, split, presentation, boundaries, ties, concurrency, crashes, eligibility changes, 100 simultaneous mutual-interest trials, old clients, saturation and switch-off.

## Not decided here

**Before rollout:** decide community, country, timing, server and picture budget, and whether scoring continues after comparison. Memes stays switched off in every released build until its open decisions are resolved and G7/G8 allow it. Attachments are outside these decisions.

## Consequences

- **Positive:** Pairing is reproducible and comparable with random.
- **Negative:** Splitting reduces the pool; some remain unpaired.

## Alternatives considered

- **Taste only:** gives no concurrent random comparison.
- **Personal decks or people swipes:** reduce shared evidence or change the product's subject.

## Revisit when

Results, coverage or scale justify another engine.

## Related rules

- `BE-006`
- `SEC-034`
- ADR-015, ADR-059, ADR-063, ADR-064
