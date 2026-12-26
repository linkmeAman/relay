This specification belongs to ADR-065; the ADR wins.

# Taste engine, version 1

Accept at most 100,000 people and 1,000 cards in a snapshot. Use checked arithmetic throughout and refuse the round on overflow instead of wrapping. A change that can alter a result needs a new engine version; one trial never mixes versions; thresholds change by a reviewed pull request.

## Arithmetic

Sort UUID bytes; card index is deck position. `l_c, a_c` are card likes and answers, `l_u, a_u` person likes and answers, `G, A` totals. Use `u128` expected chance, `i64` scores, no floats, floor division including negatives (`div_euclid`):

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

## Round

A round accepts at most 1,000 people.

Store a system-random `u64` seed and version; seed SplitMix64. For `below(n)`, `r = 2^64 mod n`; draw until `x <= 2^64-1-r`, return `x mod n`. Shuffle the `m` eligible people by swapping `i` with `below(i+1)`, `m-1` down to 1. Remove those without eligible partners. Let `len` be the number of people left after removal. In a trial, `h = 2*floor((len+2)/4)`; the first `h` people in the shuffled list form the taste group and the rest form the random group with zero scores. Pairs form only within their group. Otherwise all are taste. Wait counts consecutive misses, initially zero; reset paired people, increment everyone else, including removals and pairs invalidated at commit.

## Pairing

Run pairing and repair separately within each group. Positions follow the shuffle; `W` is score or zero. Sort eligible `i<j` by `max(wait_i,wait_j)` descending, `W` descending, then `i,j` ascending; take pairs whose members are free. Visit free `x` by wait descending, then position. The free list is fixed when this exchange step begins; someone freed during the step is not visited. Among paired `(a,b)` in both directions with `E(x,b)` and `wait_a < wait_x`, choose smallest `(wait_a, -W(x,b), b)`; pair `x,b`, freeing `a`. Repeat repair until none found: among free `x<y`, choose smallest `(0, -W(x,y), x, y, -1)` if `E(x,y)`, or `(1, W(a,b)-W(x,a)-W(y,b), x, y, a)` for paired `(a,b)` in either direction if `E(x,a)` and `E(y,b)`; respectively pair `x,y` or replace `a,b` with `x,a` and `y,b`. Priority is not a guarantee.

Choose both people’s three shared likes by lowest `(l_c*A + 10*G)/(a_c + 10)`, cross-multiplying, ties by deck position.

## Golden example

Two mutually allowed people both like every card in a 20-card deck, with no other answers: `A = G = 40`, each `a_c = l_c = 2`, each `a_u = l_u = 20`. For every card `expected = 9800` and both deviations are `200`. They have 20 shared answers and 20 shared likes, so `E` is true and `S = floor(1000 * 20 * 200 * 200 / 120) = 6666666`. All shared-like ratios tie, so the first three deck positions are selected.
