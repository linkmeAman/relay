//! Pure round selection and commit-time invalidation.

use super::{Error, MAX_ROUND_PEOPLE, Snapshot, SplitMix64, pairing};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Group {
    Taste,
    Random,
    Removed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pair {
    pub a: usize,
    pub b: usize,
    pub group: Group,
    pub score: i64,
    pub shared_likes: Vec<usize>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Round {
    pub groups: Vec<Group>,
    pub pairs: Vec<Pair>,
    pub wait: Vec<u64>,
    missed_wait: Vec<Option<u64>>,
}

/// The snapshot is ordered by UUID bytes. `allowed` must be deterministic and symmetric.
/// For n people and c cards, removal takes O(n²c), shuffling O(n), pairing
/// O(n³c) worst case, and output O(nc); auxiliary memory is O(n), in addition
/// to the snapshot. No pair matrix is allocated.
pub fn run<F>(
    snapshot: &Snapshot,
    wait: &[u64],
    seed: u64,
    trial: bool,
    allowed: F,
) -> Result<Round, Error>
where
    F: Fn(usize, usize) -> bool,
{
    let n = snapshot.answers.len();
    if n > MAX_ROUND_PEOPLE {
        return Err(Error::RoundTooLarge);
    }
    if wait.len() != n {
        return Err(Error::Size);
    }
    let mut has_partner = vec![false; n];
    for u in 0..n {
        for v in u + 1..n {
            let forward = allowed(u, v);
            if forward != allowed(v, u) {
                return Err(Error::Asymmetric);
            }
            if forward && snapshot.pair(u, v, true)?.eligible {
                has_partner[u] = true;
                has_partner[v] = true;
            }
        }
    }
    let mut order: Vec<_> = (0..n).collect();
    SplitMix64::new(seed).shuffle(&mut order)?;
    order.retain(|&u| has_partner[u]);
    let h = if trial {
        2 * ((order.len() + 2) / 4)
    } else {
        order.len()
    };
    let mut groups = vec![Group::Removed; n];
    let mut pairs = Vec::new();
    let mut paired = vec![false; n];
    for (group, list) in [(Group::Taste, &order[..h]), (Group::Random, &order[h..])] {
        for &u in list {
            groups[u] = group;
        }
        let mates = pairing::pair(list, wait, |u, v| {
            if !allowed(u, v) {
                return Ok(None);
            }
            let p = snapshot.pair(u, v, true)?;
            Ok(if p.eligible {
                Some(if group == Group::Random { 0 } else { p.score })
            } else {
                None
            })
        })?;
        for (i, mate) in mates.into_iter().enumerate() {
            if let Some(j) = mate
                && i < j
            {
                let (a, b) = (list[i].min(list[j]), list[i].max(list[j]));
                paired[a] = true;
                paired[b] = true;
                pairs.push(Pair {
                    a,
                    b,
                    group,
                    score: snapshot.pair(a, b, true)?.score,
                    shared_likes: snapshot.shared_likes(a, b)?,
                });
            }
        }
    }
    pairs.sort_by_key(|p| (p.a, p.b));
    let missed_wait: Vec<_> = wait.iter().map(|w| w.checked_add(1)).collect();
    let wait = missed_wait
        .iter()
        .enumerate()
        .map(|(i, &w)| {
            if paired[i] {
                Ok(0)
            } else {
                w.ok_or(Error::Overflow)
            }
        })
        .collect::<Result<_, _>>()?;
    Ok(Round {
        groups,
        pairs,
        wait,
        missed_wait,
    })
}

/// Drop pairs rejected at save time and increment both original waits atomically.
pub fn invalidate<F>(round: &mut Round, valid: F) -> Result<(), Error>
where
    F: Fn(usize, usize) -> bool,
{
    let mut wait = round.wait.clone();
    let mut kept = Vec::with_capacity(round.pairs.len());
    for pair in &round.pairs {
        if pair.a >= wait.len()
            || pair.b >= wait.len()
            || pair.a >= round.missed_wait.len()
            || pair.b >= round.missed_wait.len()
        {
            return Err(Error::Size);
        }
        if valid(pair.a, pair.b) {
            kept.push(pair.clone());
        } else {
            wait[pair.a] = round.missed_wait[pair.a].ok_or(Error::Overflow)?;
            wait[pair.b] = round.missed_wait[pair.b].ok_or(Error::Overflow)?;
        }
    }
    round.wait = wait;
    round.pairs = kept;
    Ok(())
}
