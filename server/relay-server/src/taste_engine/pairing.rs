//! Pairing by shuffled position, without storing a matrix of edges.

use super::Error;
use std::cmp::Reverse;

/// `edge` returns the eligible edge's weight, or `None`. It must be symmetric.
/// Memory is O(n); greedy takes O(n³) edge evaluations, exchange O(n²),
/// and repair O(n³) in the worst case. Each evaluation has the caller's cost.
pub(super) fn pair<F>(order: &[usize], wait: &[u64], edge: F) -> Result<Vec<Option<usize>>, Error>
where
    F: Fn(usize, usize) -> Result<Option<i64>, Error>,
{
    let n = order.len();
    if order.iter().any(|&u| u >= wait.len()) {
        return Err(Error::Size);
    }
    let mut mate = vec![None; n];
    let mut best_later = vec![None; n];
    let mut dirty = vec![true; n];
    loop {
        for i in 0..n {
            if mate[i].is_some() || !dirty[i] {
                continue;
            }
            dirty[i] = false;
            for j in i + 1..n {
                if mate[j].is_none()
                    && let Some(w) = edge(order[i], order[j])?
                {
                    let key = (
                        Reverse(wait[order[i]].max(wait[order[j]])),
                        Reverse(w),
                        i,
                        j,
                    );
                    if best_later[i].is_none_or(|best| key < best) {
                        best_later[i] = Some(key);
                    }
                }
            }
        }
        match best_later.iter().flatten().min().copied() {
            Some((_, _, i, j)) => {
                mate[i] = Some(j);
                mate[j] = Some(i);
                for (position, candidate) in best_later.iter_mut().enumerate() {
                    if candidate.is_some_and(|(_, _, a, b)| a == i || a == j || b == i || b == j) {
                        *candidate = None;
                        dirty[position] = true;
                    }
                }
            }
            None => break,
        }
    }
    // The free list is fixed here; people freed by an exchange are not visited.
    let mut free: Vec<_> = (0..n).filter(|&x| mate[x].is_none()).collect();
    free.sort_by_key(|&x| (Reverse(wait[order[x]]), x));
    for x in free {
        let mut best = None;
        for (b, &partner) in mate.iter().enumerate() {
            if let Some(a) = partner
                && wait[order[a]] < wait[order[x]]
                && let Some(w) = edge(order[x], order[b])?
            {
                let key = (wait[order[a]], Reverse(w), b, a);
                if best.is_none_or(|v| key < v) {
                    best = Some(key);
                }
            }
        }
        if let Some((_, _, b, a)) = best {
            mate[a] = None;
            mate[x] = Some(b);
            mate[b] = Some(x);
        }
    }
    loop {
        let mut best = None;
        for x in 0..n {
            if mate[x].is_some() {
                continue;
            }
            for y in x + 1..n {
                if mate[y].is_none()
                    && let Some(w) = edge(order[x], order[y])?
                {
                    let key = (0_u8, -i128::from(w), x, y, 0, 0);
                    if best.is_none_or(|v| key < v) {
                        best = Some(key);
                    }
                }
            }
        }
        if best.is_none() {
            for (a, &partner) in mate.iter().enumerate() {
                if let Some(b) = partner {
                    let Some(ab) = edge(order[a], order[b])? else {
                        continue;
                    };
                    let mut best_x = None;
                    for y in 0..n {
                        if mate[y].is_some() {
                            continue;
                        }
                        if let Some((neg_xa, x)) = best_x
                            && let Some(yb) = edge(order[y], order[b])?
                        {
                            let key = (1, i128::from(ab) + neg_xa - i128::from(yb), x, y, a, b);
                            if best.is_none_or(|v| key < v) {
                                best = Some(key);
                            }
                        }
                        if let Some(xa) = edge(order[y], order[a])? {
                            let candidate = (-i128::from(xa), y);
                            if best_x.is_none_or(|v| candidate < v) {
                                best_x = Some(candidate);
                            }
                        }
                    }
                }
            }
        }
        // Each repair increases the number of pairs by one, so at most n/2 repairs occur.
        match best {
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
    Ok(mate)
}
