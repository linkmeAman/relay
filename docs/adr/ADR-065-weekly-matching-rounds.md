# ADR-065: Weekly Matching Rounds

- **Status:** Accepted (by the project owner, 2026-12-25)
- **Date:** 2026-12-25
- **Deciders:** project owner

## Context

Taste matching is unproven. Half of introductions are random to test it.

## Decision

**Eligibility.** Use a pure, versioned Rust taste engine in the existing server and database; exclude messages, reply timing and personality scores. Active opted-in adults need 20 answers; exclude paused, suspended and deleted people. Require compatible city, intent and language; exclude stops, previous introductions and chats. Require 20 shared answers and three shared likes. Skips and withdrawn cards are none. Score one fixed deck, never personal cards.

**Arithmetic.** Sort UUID bytes; card index is deck position. `l_c, a_c` are card likes and answers, `l_u, a_u` person likes and answers, `G, A` totals. Use `u128` expected chance, `i64` scores, no floats, floor division including negatives (`div_euclid`):

```text
expected(u,c):                         # units of 1/10000
  if G == 0: return 200
  if G == A: return 9800
  num = (l_c*A + 10*G) * (l_u*A + 10*G) * (A-G)
  den = ((a_c-l_c)*A + 10*(A-G)) * ((a_u-l_u)*A + 10*(A-G)) * G
  return clamp((20000*num + num + den) / (2*(num+den)), 200, 9800)
d[u][c] = 0 if none, else (10000 if like else 0) - expected(u,c)
n(u,v) = count both answered; both(u,v) = count both liked
S(u,v) = floor(1000 * sum_c(d[u][c]*d[v][c]) / (n(u,v) + 100))
E(u,v) = u != v and allowed(u,v) and n(u,v) >= 20 and both(u,v) >= 3
```

**Round.** Store a system-random `u64` seed and version; seed SplitMix64. For `below(n)`, `r = 2^64 mod n`; draw until `x <= 2^64-1-r`, return `x mod n`. Shuffle the `m` eligible people by swapping `i` with `below(i+1)`, `m-1` down to 1. Remove those without eligible partners. Let `len` be the number of people left after removal. In a trial, `h = 2*floor((len+2)/4)`; the first `h` people in the shuffled list form the taste group and the rest form the random group with zero scores. Pairs form only within their group. Otherwise all are taste. Wait counts consecutive misses, initially zero; reset paired people, increment everyone else, including removals and pairs invalidated at commit.

**Pairing.** Run pairing and repair separately within each group. Positions follow the shuffle; `W` is score or zero. Sort eligible `i<j` by `max(wait_i,wait_j)` descending, `W` descending, then `i,j` ascending; take pairs whose members are free. Visit free `x` by wait descending, then position. Among paired `(a,b)` in both directions with `E(x,b)` and `wait_a < wait_x`, choose smallest `(wait_a, -W(x,b), b)`; pair `x,b`, freeing `a`. Repeat repair until none found: among free `x<y`, choose smallest `(0, -W(x,y), x, y, -1)` if `E(x,y)`, or `(1, W(a,b)-W(x,a)-W(y,b), x, y, a)` for paired `(a,b)` in either direction if `E(x,a)` and `E(y,b)`; respectively pair `x,y` or replace `a,b` with `x,a` and `y,b`. Priority is not a guarantee.

**Presentation.** Present groups identically; disclose random assignment on joining. Choose both people’s three shared likes by lowest `(l_c*A + 10*G)/(a_c + 10)`, cross-multiplying, ties by deck position. Never return score, percentage, dislike, other answer or identity before match; keep group and score server-side.

**Atomicity.** Durably reserve round number, seed, snapshot and version; resume after crashes. A fenced lease prevents concurrent writers. Commit introductions, waits and completion in one transaction, unique by `(round,user)` and unordered pair; committed retries do nothing. Compute outside the required eligibility barrier. Every eligibility change, including join, pause, leave, suspension, stops and account deletion, takes it in shared mode; saving a round takes it exclusively. Under the barrier compare membership generation and recheck every pair; a changed generation requires rechecking and dropping invalid pairs, incrementing both waits. No pair locks are needed when saving the round. Test the barrier before enabling rounds. Never expose partial rounds.

**Match.** Rounds close after six days. Show only one’s answer; retain cards despite the other’s pause, block or leave. Recheck replies; return `matched:false` when matching is impossible. On mutual interest take the eligibility barrier in shared mode, then the ADR-063 pair lock and ordered user locks; recheck memberships, stops, expiry and answers. Atomically create one unique match and reuse an existing ordinary chat or create one. Write `conversation.created` events and outbox wakes only when a chat is created. Reuse chats appearing after selection; refresh match details separately. Alerts need a separate ADR extending ADR-059; no new chat type.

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
