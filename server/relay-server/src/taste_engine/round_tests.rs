#![allow(clippy::unwrap_used)]
use super::{
    Answer, Error, Snapshot, SplitMix64, pairing,
    round::{self, Group},
};
use serde_json::Value;

fn snapshot(rows: &[&str]) -> Snapshot {
    Snapshot::new(
        rows.iter()
            .map(|r| {
                r.bytes()
                    .map(|b| match b {
                        b'L' => Answer::Like,
                        b'P' => Answer::Pass,
                        _ => Answer::None,
                    })
                    .collect()
            })
            .collect(),
    )
    .unwrap()
}

// These prototype vectors use the same rules; the prototype additionally returns
// shuffled order and separate group lists, while this API returns per-person groups.
#[test]
fn prototype_vectors() {
    let cases: Vec<Value> = serde_json::from_str(include_str!("round_vectors.json")).unwrap();
    let pairing_cases = &cases[0];
    for (input, expected) in pairing_cases["input"]
        .as_array()
        .unwrap()
        .iter()
        .zip(pairing_cases["expected"].as_array().unwrap())
    {
        let n = input["people"].as_u64().unwrap() as usize;
        let mut edges = vec![vec![None; n]; n];
        for e in input["edges_a_b_score"].as_array().unwrap() {
            let a = e[0].as_u64().unwrap() as usize;
            let b = e[1].as_u64().unwrap() as usize;
            edges[a][b] = e[2].as_i64();
            edges[b][a] = edges[a][b];
        }
        let wait: Vec<_> = input["wait"]
            .as_array()
            .unwrap()
            .iter()
            .map(|x| x.as_u64().unwrap())
            .collect();
        let mates =
            pairing::pair(&(0..n).collect::<Vec<_>>(), &wait, |a, b| Ok(edges[a][b])).unwrap();
        let expected: Vec<_> = expected["mate"]
            .as_array()
            .unwrap()
            .iter()
            .map(|x| usize::try_from(x.as_i64().unwrap()).ok())
            .collect();
        assert_eq!(mates, expected);
    }
    for case in &cases[1..] {
        let input = &case["input"];
        let rows: Vec<_> = input["answers"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap())
            .collect();
        let s = snapshot(&rows);
        let wait: Vec<_> = input["wait"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_u64().unwrap())
            .collect();
        let disallowed: Vec<_> = input["not_allowed_pairs"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| {
                (
                    p[0].as_u64().unwrap() as usize,
                    p[1].as_u64().unwrap() as usize,
                )
            })
            .collect();
        let allowed = |a: usize, b: usize| !disallowed.contains(&(a.min(b), a.max(b)));
        let result = round::run(
            &s,
            &wait,
            input["seed"].as_str().unwrap().parse().unwrap(),
            input["trial"].as_bool().unwrap(),
            allowed,
        )
        .unwrap();
        let expected = &case["expected"];
        assert_eq!(serde_json::json!(result.wait), expected["wait_after"]);
        for (name, group) in [("taste", Group::Taste), ("random", Group::Random)] {
            let mut indices: Vec<_> = expected[name]
                .as_array()
                .unwrap()
                .iter()
                .map(|v| v.as_u64().unwrap() as usize)
                .collect();
            indices.sort_unstable();
            assert_eq!(
                indices,
                result
                    .groups
                    .iter()
                    .enumerate()
                    .filter_map(|(i, g)| (*g == group).then_some(i))
                    .collect::<Vec<_>>()
            );
        }
        let pairs = expected["pairs"].as_array().unwrap();
        assert_eq!(result.pairs.len(), pairs.len());
        for (p, e) in result.pairs.iter().zip(pairs) {
            assert_eq!(
                (p.a, p.b, p.score),
                (
                    e["a"].as_u64().unwrap() as usize,
                    e["b"].as_u64().unwrap() as usize,
                    e["score"].as_i64().unwrap()
                )
            );
            assert_eq!(
                p.group,
                if e["group"] == "taste" {
                    Group::Taste
                } else {
                    Group::Random
                }
            );
            assert_eq!(serde_json::json!(p.shared_likes), e["reason_cards"]);
        }
    }
}

#[test]
fn sizes_determinism_and_invalidation() {
    // With one person nobody has a partner; all other sizes retain everybody.
    let sizes = [
        (0, 0, 0),
        (0, 0, 1),
        (2, 0, 0),
        (2, 1, 0),
        (2, 2, 0),
        (2, 3, 0),
        (4, 2, 0),
        (4, 3, 0),
        (4, 4, 0),
        (4, 5, 0),
    ];
    for (n, &(taste, random, removed)) in sizes.iter().enumerate() {
        let s = Snapshot::new(vec![vec![Answer::Like; 20]; n]).unwrap();
        let old = vec![2; n];
        let r = round::run(&s, &old, 42, true, |_, _| true).unwrap();
        assert_eq!(r, round::run(&s, &old, 42, true, |_, _| true).unwrap());
        assert_eq!(
            (
                r.groups.iter().filter(|&&g| g == Group::Taste).count(),
                r.groups.iter().filter(|&&g| g == Group::Random).count(),
                r.groups.iter().filter(|&&g| g == Group::Removed).count()
            ),
            (taste, random, removed)
        );
        let mut seen = vec![false; n];
        for p in &r.pairs {
            assert!(p.a < p.b && !seen[p.a] && !seen[p.b]);
            assert_eq!(r.groups[p.a], r.groups[p.b]);
            assert!(s.pair(p.a, p.b, true).unwrap().eligible);
            assert_eq!(r.wait[p.a], 0);
            assert_eq!(r.wait[p.b], 0);
            seen[p.a] = true;
            seen[p.b] = true;
        }
        for i in 0..n {
            if !seen[i] {
                assert_eq!(r.wait[i], 3);
            }
        }
        let mut rejected = r.clone();
        round::invalidate(&mut rejected, |_, _| false).unwrap();
        assert!(rejected.pairs.is_empty());
        assert_eq!(rejected.wait, vec![3; n]);
    }
    let s = snapshot(&["LLLLLLLLLLLLLLLLLLLL", "LLLLLLLLLLLLLLLLLLLL"]);
    assert_eq!(
        round::run(&s, &[0, 0], 0, false, |a, b| a < b),
        Err(Error::Asymmetric)
    );
    let mut r = round::run(&s, &[u64::MAX, 0], 0, false, |_, _| true).unwrap();
    let before = r.clone();
    assert_eq!(
        round::invalidate(&mut r, |_, _| false),
        Err(Error::Overflow)
    );
    assert_eq!(r, before);
}

// Exchange: greedy takes 0-1; free 2 displaces 1 to pair 0-2.
// Repair: greedy takes 1-2; free 0 and 3 replace it by 0-1 and 2-3.
#[test]
fn exchange_and_repair() {
    for (edges, wait, expected) in [
        (
            vec![(0, 1, 50), (0, 2, 10), (0, 3, 5)],
            vec![1, 0, 1, 0],
            vec![Some(2), None, Some(0), None],
        ),
        (
            vec![(1, 2, 10), (0, 1, 1), (2, 3, 1)],
            vec![0, 0, 0, 0],
            vec![Some(1), Some(0), Some(3), Some(2)],
        ),
    ] {
        let got = pairing::pair(&[0, 1, 2, 3], &wait, |a, b| {
            Ok(edges
                .iter()
                .find_map(|&(x, y, w)| ((a == x && b == y) || (a == y && b == x)).then_some(w)))
        })
        .unwrap();
        assert_eq!(got, expected);
    }
}

// Independent reference: explicitly sort all edges and all repair candidates.
fn reference(edges: &[Vec<Option<i64>>], wait: &[u64]) -> Vec<Option<usize>> {
    let n = wait.len();
    let mut mate = vec![None; n];
    let mut candidates = Vec::new();
    for (a, row) in edges.iter().enumerate() {
        for (b, &weight) in row.iter().enumerate().skip(a + 1) {
            if let Some(w) = weight {
                candidates.push((
                    std::cmp::Reverse(wait[a].max(wait[b])),
                    std::cmp::Reverse(w),
                    a,
                    b,
                ));
            }
        }
    }
    candidates.sort();
    for (_, _, a, b) in candidates {
        if mate[a].is_none() && mate[b].is_none() {
            mate[a] = Some(b);
            mate[b] = Some(a);
        }
    }
    let mut free: Vec<_> = (0..n).filter(|&i| mate[i].is_none()).collect();
    free.sort_by_key(|&i| (std::cmp::Reverse(wait[i]), i));
    for x in free {
        let mut options = Vec::new();
        for (b, &partner) in mate.iter().enumerate() {
            if let (Some(a), Some(w)) = (partner, edges[x][b])
                && wait[a] < wait[x]
            {
                options.push((wait[a], std::cmp::Reverse(w), b, a));
            }
        }
        options.sort();
        if let Some(&(_, _, b, a)) = options.first() {
            mate[a] = None;
            mate[b] = Some(x);
            mate[x] = Some(b);
        }
    }
    loop {
        let mut options = Vec::new();
        for x in 0..n {
            for y in x + 1..n {
                if mate[x].is_some() || mate[y].is_some() {
                    continue;
                }
                if let Some(w) = edges[x][y] {
                    options.push((0, -i128::from(w), x, y, 0, 0));
                }
                for (a, &partner) in mate.iter().enumerate() {
                    if let Some(b) = partner
                        && let (Some(xa), Some(yb)) = (edges[x][a], edges[y][b])
                    {
                        options.push((
                            1,
                            i128::from(edges[a][b].unwrap()) - i128::from(xa) - i128::from(yb),
                            x,
                            y,
                            a,
                            b,
                        ));
                    }
                }
            }
        }
        options.sort();
        match options.first().copied() {
            None => break,
            Some((0, _, x, y, _, _)) => {
                mate[x] = Some(y);
                mate[y] = Some(x);
            }
            Some((_, _, x, y, a, b)) => {
                mate[x] = Some(a);
                mate[a] = Some(x);
                mate[y] = Some(b);
                mate[b] = Some(y);
            }
        }
    }
    mate
}

#[test]
fn small_graphs_match_reference() {
    let mut rng = SplitMix64::new(0x4261);
    for _ in 0..4_000 {
        let n = (rng.next_u64() % 13) as usize;
        let wait: Vec<_> = (0..n).map(|_| rng.next_u64() % 4).collect();
        let mut edges = vec![vec![None; n]; n];
        for a in 0..n {
            for b in a + 1..n {
                if !rng.next_u64().is_multiple_of(3) {
                    let w = (rng.next_u64() % 11) as i64 - 5;
                    edges[a][b] = Some(w);
                    edges[b][a] = Some(w);
                }
            }
        }
        assert_eq!(
            pairing::pair(&(0..n).collect::<Vec<_>>(), &wait, |a, b| Ok(edges[a][b])).unwrap(),
            reference(&edges, &wait)
        );
    }
}

#[test]
fn sorted_input_rows_are_reproducible() {
    let mut people = [
        (3, "LLLLLLLLLLLLLLLLLLLL"),
        (1, "LLLPPPPPPPPPPPPPPPPP"),
        (2, "LLLLLPPPPPPPPPPPPPPP"),
    ];
    people.sort_by_key(|p| p.0);
    let rows: Vec<_> = people.iter().map(|p| p.1).collect();
    let first = round::run(&snapshot(&rows), &[1, 2, 3], 91, false, |_, _| true).unwrap();
    people.reverse();
    people.sort_by_key(|p| p.0);
    let rows: Vec<_> = people.iter().map(|p| p.1).collect();
    assert_eq!(
        first,
        round::run(&snapshot(&rows), &[1, 2, 3], 91, false, |_, _| true).unwrap()
    );
}

fn random_word(state: &mut u64) -> u64 {
    *state = state.wrapping_add(0x9e3779b97f4a7c15);
    let mut z = *state;
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d049bb133111eb);
    z ^ (z >> 31)
}

#[test]
fn small_rounds_match_reference() {
    let mut state = 918_273_u64;
    for _ in 0..100 {
        let n = (random_word(&mut state) % 9) as usize;
        let rows: Vec<Vec<Answer>> = (0..n)
            .map(|_| {
                (0..24)
                    .map(|_| match random_word(&mut state) % 8 {
                        0 => Answer::None,
                        1 | 2 => Answer::Pass,
                        _ => Answer::Like,
                    })
                    .collect()
            })
            .collect();
        let s = Snapshot::new(rows).unwrap();
        let wait: Vec<_> = (0..n).map(|_| random_word(&mut state) % 4).collect();
        let mut allowed = vec![vec![false; n]; n];
        for a in 0..n {
            for b in a + 1..n {
                allowed[a][b] = !random_word(&mut state).is_multiple_of(4);
                allowed[b][a] = allowed[a][b];
            }
        }
        let seed = random_word(&mut state);
        let trial = random_word(&mut state).is_multiple_of(2);
        let actual = round::run(&s, &wait, seed, trial, |a, b| allowed[a][b]).unwrap();
        let mut graph = vec![vec![None; n]; n];
        for a in 0..n {
            for b in a + 1..n {
                let p = s.pair(a, b, allowed[a][b]).unwrap();
                if p.eligible {
                    graph[a][b] = Some(p.score);
                    graph[b][a] = Some(p.score);
                }
            }
        }
        let mut order: Vec<_> = (0..n).collect();
        let mut random = seed;
        for i in (1..n).rev() {
            let bound = (i + 1) as u64;
            let remainder = ((1_u128 << 64) % u128::from(bound)) as u64;
            let draw = loop {
                let x = random_word(&mut random);
                if x <= u64::MAX - remainder {
                    break x;
                }
            };
            order.swap(i, (draw % bound) as usize);
        }
        order.retain(|&u| graph[u].iter().any(Option::is_some));
        let h = if trial {
            2 * ((order.len() + 2) / 4)
        } else {
            order.len()
        };
        let mut groups = vec![Group::Removed; n];
        let mut expected_pairs = Vec::new();
        let mut new_wait: Vec<_> = wait.iter().map(|w| w + 1).collect();
        for (group, list) in [(Group::Taste, &order[..h]), (Group::Random, &order[h..])] {
            for &u in list {
                groups[u] = group;
            }
            let edges: Vec<Vec<_>> = list
                .iter()
                .map(|&u| {
                    list.iter()
                        .map(|&v| graph[u][v].map(|w| if group == Group::Random { 0 } else { w }))
                        .collect()
                })
                .collect();
            for (i, mate) in reference(&edges, &list.iter().map(|&u| wait[u]).collect::<Vec<_>>())
                .into_iter()
                .enumerate()
            {
                if let Some(j) = mate
                    && i < j
                {
                    let (a, b) = (list[i].min(list[j]), list[i].max(list[j]));
                    new_wait[a] = 0;
                    new_wait[b] = 0;
                    expected_pairs.push((
                        a,
                        b,
                        group,
                        graph[a][b].unwrap(),
                        s.shared_likes(a, b).unwrap(),
                    ));
                }
            }
        }
        expected_pairs.sort_by_key(|p| (p.0, p.1));
        assert_eq!(actual.groups, groups);
        assert_eq!(actual.wait, new_wait);
        assert_eq!(
            actual
                .pairs
                .iter()
                .map(|p| (p.a, p.b, p.group, p.score, p.shared_likes.clone()))
                .collect::<Vec<_>>(),
            expected_pairs
        );
    }
}

#[test]
fn round_limit_and_wait_errors() {
    let s = Snapshot::new(vec![vec![]; super::MAX_ROUND_PEOPLE]).unwrap();
    assert!(
        round::run(&s, &vec![0; super::MAX_ROUND_PEOPLE], 0, false, |_, _| {
            false
        })
        .is_ok()
    );
    let s = Snapshot::new(vec![vec![]; super::MAX_ROUND_PEOPLE + 1]).unwrap();
    let calls = std::cell::Cell::new(0);
    assert_eq!(
        round::run(
            &s,
            &vec![0; super::MAX_ROUND_PEOPLE + 1],
            0,
            false,
            |_, _| {
                calls.set(calls.get() + 1);
                false
            }
        ),
        Err(Error::RoundTooLarge)
    );
    assert_eq!(calls.get(), 0);
    assert_eq!(
        round::run(&s, &[], 0, false, |_, _| false),
        Err(Error::RoundTooLarge)
    );
    let s = snapshot(&["", ""]);
    assert_eq!(
        round::run(&s, &[0], 0, false, |_, _| false),
        Err(Error::Size)
    );
    assert_eq!(
        round::run(&s, &[u64::MAX, 0], 0, false, |_, _| false),
        Err(Error::Overflow)
    );
}

#[test]
fn invalidation_preserves_each_original_wait_and_is_idempotent() {
    let s = Snapshot::new(vec![vec![Answer::Like; 20]; 4]).unwrap();
    let old = [2, 5, 8, 11];
    let mut r = round::run(&s, &old, 17, false, |_, _| true).unwrap();
    assert_eq!(r.pairs.len(), 2);
    let kept = r.pairs[0].clone();
    let dropped = r.pairs[1].clone();
    round::invalidate(&mut r, |a, b| (a, b) == (kept.a, kept.b)).unwrap();
    assert_eq!(r.pairs, vec![kept.clone()]);
    assert_eq!((r.wait[kept.a], r.wait[kept.b]), (0, 0));
    assert_eq!(
        (r.wait[dropped.a], r.wait[dropped.b]),
        (old[dropped.a] + 1, old[dropped.b] + 1)
    );
    let before = r.clone();
    round::invalidate(&mut r, |a, b| (a, b) == (kept.a, kept.b)).unwrap();
    assert_eq!(r, before);
}

#[test]
fn exchange_order_and_repair_regressions() {
    type Edge = (usize, usize, i64);
    type Case<'a> = (&'a [u64], &'a [Edge], &'a [(usize, usize)]);
    let cases: &[Case<'_>] = &[
        (
            &[2, 1, 0, 2, 1, 2],
            &[
                (0, 2, 0),
                (0, 4, 2),
                (0, 5, 1),
                (1, 2, 1),
                (1, 3, 0),
                (1, 4, 0),
                (2, 3, 2),
                (2, 4, 1),
                (3, 5, 1),
                (4, 5, 2),
            ],
            &[(0, 4), (1, 2), (3, 5)],
        ),
        (
            &[0, 2, 1, 2, 2],
            &[(0, 2, 0), (0, 4, 1), (1, 2, 2), (1, 3, 2), (2, 4, 2)],
            &[(0, 4), (1, 3)],
        ),
        (
            &[2, 0, 0, 0],
            &[(0, 1, 0), (0, 2, 1), (0, 3, 1), (1, 2, 1), (2, 3, 2)],
            &[(0, 1), (2, 3)],
        ),
        // Two independent 4-person components each require a replacement.
        (
            &[0; 8],
            &[
                (1, 2, 10),
                (0, 1, 1),
                (2, 3, 1),
                (5, 6, 10),
                (4, 5, 1),
                (6, 7, 1),
            ],
            &[(0, 1), (2, 3), (4, 5), (6, 7)],
        ),
        // Each exchange frees a person who can pair directly with the remaining free person.
        (
            &[1, 0, 1, 0, 1, 0, 1, 0],
            &[
                (0, 1, 50),
                (0, 2, 10),
                (1, 3, 5),
                (4, 5, 50),
                (4, 6, 10),
                (5, 7, 5),
            ],
            &[(0, 2), (1, 3), (4, 6), (5, 7)],
        ),
    ];
    for &(wait, edges, expected) in cases {
        let mates = pairing::pair(&(0..wait.len()).collect::<Vec<_>>(), wait, |a, b| {
            Ok(edges
                .iter()
                .find_map(|&(x, y, w)| ((a == x && b == y) || (a == y && b == x)).then_some(w)))
        })
        .unwrap();
        let pairs: Vec<_> = mates
            .iter()
            .enumerate()
            .filter_map(|(a, &b)| b.filter(|&b| a < b).map(|b| (a, b)))
            .collect();
        assert_eq!(pairs, expected);
    }
}
