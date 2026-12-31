//! Solves a board the way a person does, and proves that it has one solution.
//!
//! A set of cells is a `u64`, bit `row * size + column`.

use super::{Night, Slope};

/// Rows, columns and areas of a board as sets of cells, and what a fire rules out.
pub(super) struct Board {
    size: u32,
    /// The rows, then the columns, then the areas.
    units: Vec<u64>,
    /// Extra units from smoke cells: up to 8 neighbors around each smoking cell.
    smokes: Vec<u64>,
    /// Cells that can never hold a fire (wet cells in rain, smoking cells in smoke).
    never_open: u64,
    /// For each cell: every other cell that can't hold a fire next to one there.
    blocked: Vec<u64>,
}

/// The state while solving: `open` cells may still hold a fire, `fires` hold one.
#[derive(Clone, Copy)]
pub(super) struct State {
    pub(super) open: u64,
    pub(super) fires: u64,
}

/// The cells of a set in ascending order.
pub(super) fn cells(mut set: u64) -> impl Iterator<Item = u32> {
    std::iter::from_fn(move || {
        if set == 0 {
            return None;
        }
        let cell = set.trailing_zeros();
        set &= set - 1;
        Some(cell)
    })
}

/// The up to 8 cells touching `cell`, excluding `cell` itself.
pub(super) fn around(size: u32, cell: u32) -> u64 {
    let (row, column) = (cell / size, cell % size);
    let mut set = 0_u64;
    for dr in 0..=2_u32 {
        for dc in 0..=2_u32 {
            if dr == 1 && dc == 1 {
                continue;
            }
            let r = row + dr;
            let c = column + dc;
            if (1..=size).contains(&r) && (1..=size).contains(&c) {
                let target = (r - 1) * size + (c - 1);
                set |= 1_u64.checked_shl(target).unwrap_or(0);
            }
        }
    }
    set
}

fn bit(cell: u32) -> u64 {
    1_u64.checked_shl(cell).unwrap_or(0)
}

impl Board {
    /// `areas` holds one area number below `size` for each of the `size * size` cells.
    pub(super) fn new(size: u32, areas: &[u8], night: &Night) -> Self {
        let count = size * size;
        let side = usize::try_from(size).unwrap_or(0);
        let mut units = vec![0_u64; 3 * side];
        for cell in 0..count {
            let area = usize::try_from(cell)
                .ok()
                .and_then(|c| areas.get(c))
                .map_or(0, |a| u32::from(*a));
            for unit in [cell / size, size + cell % size, 2 * size + area] {
                if let Some(slot) = usize::try_from(unit).ok().and_then(|u| units.get_mut(u)) {
                    *slot |= bit(cell);
                }
            }
        }
        let (never_open, smokes) = match night {
            Night::Clear | Night::Wind(_) => (0_u64, Vec::new()),
            Night::Rain(wet) => {
                let mask = wet
                    .iter()
                    .map(|cell| u32::from(*cell))
                    .filter(|cell| *cell < count)
                    .fold(0_u64, |all, cell| all | bit(cell));
                (mask, Vec::new())
            }
            Night::Smoke(smoking) => {
                let mask = smoking
                    .iter()
                    .map(|cell| u32::from(*cell))
                    .filter(|cell| *cell < count)
                    .fold(0_u64, |all, cell| all | bit(cell));
                let smoke_units = smoking
                    .iter()
                    .map(|cell| {
                        let c = u32::from(*cell);
                        if c < count { around(size, c) } else { 0 }
                    })
                    .collect();
                (mask, smoke_units)
            }
        };
        let wind = match night {
            Night::Wind(slope) => Some(*slope),
            _ => None,
        };
        let blocked = (0..count)
            .map(|cell| {
                let mask = bit(cell);
                let mut set = units
                    .iter()
                    .chain(smokes.iter())
                    .filter(|unit| *unit & mask != 0)
                    .fold(around(size, cell), |all, unit| all | unit);
                if let Some(slope) = wind {
                    let (r, c) = (cell / size, cell % size);
                    for other in 0..count {
                        let (or, oc) = (other / size, other % size);
                        let same_diag = match slope {
                            Slope::Falling => r + oc == or + c,
                            Slope::Rising => r + c == or + oc,
                        };
                        if same_diag {
                            set |= bit(other);
                        }
                    }
                }
                set & !mask
            })
            .collect();
        Self {
            size,
            units,
            smokes,
            never_open,
            blocked,
        }
    }

    /// Every non-blocked cell open, no fire placed.
    pub(super) fn start(&self) -> State {
        State {
            open: self.units.iter().fold(0, |all, unit| all | unit) & !self.never_open,
            fires: 0,
        }
    }

    fn blocks(&self, cell: u32) -> u64 {
        usize::try_from(cell)
            .ok()
            .and_then(|c| self.blocked.get(c))
            .copied()
            .unwrap_or(u64::MAX)
    }

    /// Puts a fire on an open cell.
    pub(super) fn place(&self, state: &mut State, cell: u32) {
        state.fires |= bit(cell);
        state.open &= !(self.blocks(cell) | bit(cell));
    }

    /// Units that still need a fire, with their open cells.
    /// Kinds 0..3 are rows, columns, areas; kind 3 is smoke units.
    fn waiting(&self, state: State, kind: usize) -> Vec<u64> {
        if kind == 3 {
            return self
                .smokes
                .iter()
                .filter(|unit| *unit & state.fires == 0)
                .map(|unit| *unit & state.open)
                .collect();
        }
        let size = usize::try_from(self.size).unwrap_or(0);
        self.units
            .iter()
            .skip(kind * size)
            .take(size)
            .filter(|unit| *unit & state.fires == 0)
            .map(|unit| unit & state.open)
            .collect()
    }

    /// The solutions of this board, at most `limit`, each as a set of fires.
    pub(super) fn solutions(&self, limit: usize) -> Vec<u64> {
        let mut found = Vec::new();
        self.search(self.start(), 0, limit, &mut found);
        found
    }

    fn search(&self, state: State, row: u32, limit: usize, found: &mut Vec<u64>) {
        if found.len() >= limit {
            return;
        }
        if self.smokes.iter().any(|smoke| {
            let hits = (*smoke & state.fires).count_ones();
            hits > 1 || (hits == 0 && (*smoke & state.open) == 0)
        }) {
            return;
        }
        if row == self.size {
            if self
                .smokes
                .iter()
                .all(|smoke| (*smoke & state.fires).count_ones() == 1)
            {
                found.push(state.fires);
            }
            return;
        }
        let line = usize::try_from(row)
            .ok()
            .and_then(|r| self.units.get(r))
            .map_or(0, |unit| unit & state.open);
        for cell in cells(line) {
            let mut next = state;
            self.place(&mut next, cell);
            self.search(next, row + 1, limit, found);
        }
    }

    /// The next fire that follows without guessing. `None` when these steps lead no further.
    pub(super) fn next_fire(&self, state: &mut State) -> Option<u32> {
        loop {
            for kind in 0..4 {
                for unit in self.waiting(*state, kind) {
                    if unit.count_ones() == 1 {
                        return Some(unit.trailing_zeros());
                    }
                }
            }
            let before = state.open;
            self.confine(state);
            if state.open == before {
                self.exclude(state);
            }
            if state.open == before {
                return None;
            }
        }
    }

    /// Units whose open cells lie in as many units of another kind own those:
    /// nothing else in them can hold a fire.
    fn confine(&self, state: &mut State) {
        // Two smokes may share one fire, so only single smokes can confine another kind.
        for (from, to, pairs) in [
            (2, 0, true),
            (2, 1, true),
            (0, 2, true),
            (1, 2, true),
            (0, 3, true),
            (1, 3, true),
            (2, 3, true),
            (3, 0, false),
            (3, 1, false),
            (3, 2, false),
        ] {
            let owners = self.waiting(*state, from);
            let others = self.waiting(*state, to);
            for (index, first) in owners.iter().enumerate() {
                let limit = if pairs { owners.len() } else { 1 };
                for second in owners.iter().skip(index).take(limit) {
                    if *first == 0 || *second == 0 {
                        continue;
                    }
                    let own = first | second;
                    let wanted = if first == second { 1 } else { 2 };
                    let touched: Vec<u64> = others
                        .iter()
                        .copied()
                        .filter(|unit| unit & own != 0)
                        .collect();
                    if touched.len() == wanted {
                        let all = touched.iter().fold(0, |all, unit| all | unit);
                        // Only valid when every open cell of `own` lies inside `touched`
                        // (smokes do not cover the whole board).
                        if own & !all == 0 {
                            state.open &= !(all & !own);
                        }
                    }
                }
            }
        }
    }

    /// A cell whose fire would leave some row, column, area or smoke without any place is out.
    fn exclude(&self, state: &mut State) {
        for cell in cells(state.open) {
            let left = state.open & !self.blocks(cell);
            let kills = (0..4)
                .flat_map(|kind| self.waiting(*state, kind))
                .any(|unit| unit & left == 0);
            if kills {
                state.open &= !bit(cell);
            }
        }
    }

    /// Whether the steps above find every fire.
    pub(super) fn solvable_by_logic(&self) -> bool {
        let mut state = self.start();
        while let Some(cell) = self.next_fire(&mut state) {
            self.place(&mut state, cell);
        }
        state.fires.count_ones() == self.size
            && self
                .smokes
                .iter()
                .all(|smoke| (*smoke & state.fires).count_ones() == 1)
    }
}
