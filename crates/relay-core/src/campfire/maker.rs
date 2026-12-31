//! Makes the puzzle of a date or number, version 1.
//!
//! Never change what this file produces: two phones with different versions of Relay must
//! show the same puzzle. Another way of making puzzles gets a new version and new names.

use super::{
    Night, Puzzle, PuzzleId, Slope,
    logic::{Board, around, cells},
};
use crate::CoreError;

/// How often a new board is tried, and how often one board is repaired.
const BOARDS: u32 = 400;
const REPAIRS: u32 = 60;

/// Which night rule a day calls for before fallback to `spare`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum NightKind {
    Clear,
    Rain,
    Wind,
    Smoke,
}

/// Splitmix64, written out so that no other version can change it.
struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    /// A number below `end`; `end` is small, so the tiny imbalance does not matter.
    fn below(&mut self, end: u32) -> u32 {
        u32::try_from(self.next() % u64::from(end.max(1))).unwrap_or(0)
    }

    fn pick(&mut self, set: u64) -> Option<u32> {
        let index = usize::try_from(self.below(set.count_ones())).ok()?;
        cells(set).nth(index)
    }
}

/// Days elapsed since 2026-01-01 using proleptic Gregorian civil calendar arithmetic.
pub(crate) fn days_since_2026(year: u16, month: u8, day: u8) -> u32 {
    // Civil day count for 2026-01-01 under Howard Hinnant's shifted-March epoch.
    const EPOCH_2026: u32 = 739_922;
    let y = u32::from(year) - u32::from(month <= 2);
    let m = if month <= 2 {
        u32::from(month) + 9
    } else {
        u32::from(month) - 3
    };
    let era = y / 400;
    let yoe = y - era * 400;
    let doy = (153 * m + 2) / 5 + u32::from(day.saturating_sub(1));
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe;
    days.saturating_sub(EPOCH_2026)
}

fn group_order(group: u64) -> [NightKind; 4] {
    let mut kinds = [
        NightKind::Clear,
        NightKind::Rain,
        NightKind::Wind,
        NightKind::Smoke,
    ];
    let mut random = Random((1 << 60) | (3 << 56) | group);
    for end in (2..=4_u32).rev() {
        let pick = usize::try_from(random.below(end)).unwrap_or(0);
        let tail = usize::try_from(end - 1).unwrap_or(0);
        kinds.swap(pick, tail);
    }
    kinds
}

/// Scheduled night kind for `days` days since 2026-01-01:
/// every four-day group has all four kinds, never the same kind twice in a row.
pub(super) fn night_kind(days: u32) -> NightKind {
    let group = u64::from(days / 4);
    let mut order = group_order(group);
    // Swapping the first two entries preserves the last entry of group `g - 1`,
    // so only the immediately preceding group ever needs to be consulted.
    if let Some(prev) = group.checked_sub(1)
        && group_order(prev).last() == order.first()
    {
        order.swap(0, 1);
    }
    let pos = usize::try_from(days % 4).unwrap_or(0);
    order.get(pos).copied().unwrap_or(NightKind::Clear)
}

/// Width and height of the board that belongs to an id.
pub(super) fn size_of(id: PuzzleId) -> u8 {
    match id {
        PuzzleId::Practice { size, .. } => size.clamp(6, 8),
        PuzzleId::Daily { year, month, day } => {
            // Sakamoto's weekday, 0 is Sunday.
            const SHIFT: [u32; 12] = [0, 3, 2, 5, 0, 3, 5, 1, 4, 6, 2, 4];
            let y = u32::from(year) - u32::from(month < 3);
            let shift = SHIFT
                .get(usize::from(month.saturating_sub(1)))
                .copied()
                .unwrap_or(0);
            match (y + y / 4 - y / 100 + y / 400 + shift + u32::from(day)) % 7 {
                0 => 8,
                1..=3 => 6,
                _ => 7,
            }
        }
    }
}

fn seed(id: PuzzleId) -> u64 {
    let (kind, number) = match id {
        PuzzleId::Daily { year, month, day } => (
            1,
            u64::from(year) * 10_000 + u64::from(month) * 100 + u64::from(day),
        ),
        PuzzleId::Practice { number, size } => (2, u64::from(number) * 10 + u64::from(size)),
    };
    // The first digit is the version of this maker.
    (1 << 60) | (kind << 56) | number
}

/// The puzzle of `id`. The same id gives the same board for ever.
/// Refuses invalid dates, practice numbers and board sizes.
pub fn puzzle(id: PuzzleId) -> Result<Puzzle, CoreError> {
    if !id.valid() {
        return Err(CoreError::InvalidInput);
    }
    let size = size_of(id);
    let mut random = Random(seed(id));
    let kind = match id {
        PuzzleId::Daily { year, month, day } => night_kind(days_since_2026(year, month, day)),
        PuzzleId::Practice { .. } => NightKind::Clear,
    };
    let (areas, night) = (0..BOARDS)
        .find_map(|_| attempt(u32::from(size), kind, &mut random))
        .unwrap_or_else(|| (spare(size, &mut random), Night::Clear));
    Ok(Puzzle {
        id,
        size,
        areas,
        night,
    })
}

/// One try: places the fires, grows areas around them, picks the night's cells, then changes
/// single cells until the placed fires are the only solution.
fn attempt(size: u32, kind: NightKind, random: &mut Random) -> Option<(Vec<u8>, Night)> {
    let slope = match kind {
        NightKind::Wind => {
            if random.below(2) == 0 {
                Slope::Falling
            } else {
                Slope::Rising
            }
        }
        _ => Slope::Falling,
    };
    let fires = match kind {
        NightKind::Wind => place_fires_wind(size, slope, random)?,
        _ => place_fires(size, random)?,
    };
    let mut areas = grow(size, &fires, random);
    let wanted = fires.iter().fold(0_u64, |all, cell| all | 1 << cell);
    let night = choose_night(size, kind, slope, wanted, random)?;
    for _ in 0..REPAIRS {
        let board = Board::new(size, &areas, &night);
        let Some(other) = board
            .solutions(2)
            .into_iter()
            .find(|solution| *solution != wanted)
        else {
            let needed = matches!(kind, NightKind::Clear)
                || Board::new(size, &areas, &Night::Clear).solutions(2).len() > 1;
            return (shapes_fit(size, &areas) && needed && board.solvable_by_logic())
                .then_some((areas, night));
        };
        repair(size, &mut areas, other & !wanted, random)?;
    }
    None
}

fn all_cells_mask(size: u32) -> u64 {
    let count = size * size;
    if count >= 64 {
        u64::MAX
    } else {
        (1_u64 << count) - 1
    }
}

fn choose_night(
    size: u32,
    kind: NightKind,
    slope: Slope,
    wanted: u64,
    random: &mut Random,
) -> Option<Night> {
    match kind {
        NightKind::Clear => Some(Night::Clear),
        NightKind::Wind => Some(Night::Wind(slope)),
        NightKind::Rain => {
            let count = 3 + random.below(4);
            let mut pool = all_cells_mask(size) & !wanted;
            let mut wet = Vec::new();
            for _ in 0..count {
                let cell = random.pick(pool)?;
                pool &= !(1 << cell);
                wet.push(u8::try_from(cell).ok()?);
            }
            wet.sort_unstable();
            Some(Night::Rain(wet))
        }
        NightKind::Smoke => {
            let count = 1 + random.below(3);
            let mut pool = cells(all_cells_mask(size) & !wanted)
                .filter(|cell| (around(size, *cell) & wanted).count_ones() == 1)
                .fold(0_u64, |all, cell| all | 1 << cell);
            let mut smoking = Vec::new();
            for _ in 0..count {
                let cell = random.pick(pool)?;
                pool &= !(1 << cell);
                smoking.push(u8::try_from(cell).ok()?);
            }
            smoking.sort_unstable();
            Some(Night::Smoke(smoking))
        }
    }
}

/// One fire per row and column, none next to another; the cells in row order.
fn place_fires(size: u32, random: &mut Random) -> Option<Vec<u32>> {
    let mut free = (1_u64 << size) - 1;
    let mut fires = Vec::new();
    let mut last: Option<u32> = None;
    for row in 0..size {
        let near = last.map_or(0, |column| (1_u64 << column) << 1 | (1 << column) >> 1);
        let column = random.pick(free & !near)?;
        free &= !(1 << column);
        fires.push(row * size + column);
        last = Some(column);
    }
    Some(fires)
}

fn wind_diag_bit(size: u32, row: u32, col: u32, slope: Slope) -> u64 {
    let index = match slope {
        Slope::Falling => row + size - 1 - col,
        Slope::Rising => row + col,
    };
    1_u64.checked_shl(index).unwrap_or(0)
}

struct WindPlacer<'a> {
    size: u32,
    slope: Slope,
    fires: &'a mut Vec<u32>,
    random: &'a mut Random,
}

impl WindPlacer<'_> {
    fn step(&mut self, row: u32, free: u64, last: Option<u32>, used_diag: u64) -> bool {
        if row == self.size {
            return true;
        }
        let near = last.map_or(0, |column| (1_u64 << column) << 1 | (1 << column) >> 1);
        let mut choices = cells(free & !near)
            .filter(|&col| used_diag & wind_diag_bit(self.size, row, col, self.slope) == 0)
            .fold(0_u64, |all, col| all | 1 << col);
        while let Some(column) = self.random.pick(choices) {
            choices &= !(1 << column);
            self.fires.push(row * self.size + column);
            if self.step(
                row + 1,
                free & !(1 << column),
                Some(column),
                used_diag | wind_diag_bit(self.size, row, column, self.slope),
            ) {
                return true;
            }
            self.fires.pop();
        }
        false
    }
}

/// One fire per row and column, none touching, none sharing a wind diagonal.
fn place_fires_wind(size: u32, slope: Slope, random: &mut Random) -> Option<Vec<u32>> {
    let free = 1_u64.checked_shl(size)?.wrapping_sub(1);
    let mut fires = Vec::with_capacity(usize::try_from(size).ok()?);
    let mut placer = WindPlacer {
        size,
        slope,
        fires: &mut fires,
        random,
    };
    placer.step(0, free, None, 0).then_some(fires)
}

/// The cells beside, above and below a cell.
fn beside(size: u32, cell: u32) -> u64 {
    let (row, column) = (cell / size, cell % size);
    let mut set = 0;
    if row > 0 {
        set |= 1 << (cell - size);
    }
    if row + 1 < size {
        set |= 1 << (cell + size);
    }
    if column > 0 {
        set |= 1 << (cell - 1);
    }
    if column + 1 < size {
        set |= 1 << (cell + 1);
    }
    set
}

fn area_at(areas: &[u8], cell: u32) -> Option<u8> {
    usize::try_from(cell)
        .ok()
        .and_then(|c| areas.get(c))
        .copied()
}

/// Every fire's area takes free cells next to it, one at a time, until none is left.
fn grow(size: u32, fires: &[u32], random: &mut Random) -> Vec<u8> {
    const FREE: u8 = u8::MAX;
    let count = usize::try_from(size * size).unwrap_or(0);
    let mut areas = vec![FREE; count];
    for (area, cell) in (0_u8..).zip(fires) {
        if let Some(slot) = usize::try_from(*cell).ok().and_then(|c| areas.get_mut(c)) {
            *slot = area;
        }
    }
    let mut left = all_cells_mask(size);
    left = fires.iter().fold(left, |left, cell| left & !(1 << cell));
    while left != 0 {
        let edge = cells(left)
            .filter(|cell| cells(beside(size, *cell)).any(|near| left & (1 << near) == 0))
            .fold(0_u64, |all, cell| all | 1 << cell);
        let Some(cell) = random.pick(edge) else { break };
        let near = random.pick(beside(size, cell) & !left);
        if let (Some(area), Some(slot)) = (
            near.and_then(|near| area_at(&areas, near)),
            usize::try_from(cell).ok().and_then(|c| areas.get_mut(c)),
        ) {
            *slot = area;
        }
        left &= !(1 << cell);
    }
    areas
}

/// Gives one of `cells_of_other`, the fires of a second solution, to a neighbouring area, so
/// that this solution has two fires in one area. The areas stay connected.
fn repair(size: u32, areas: &mut [u8], cells_of_other: u64, random: &mut Random) -> Option<()> {
    let mut left = cells_of_other;
    while let Some(cell) = random.pick(left) {
        left &= !(1 << cell);
        let own = area_at(areas, cell)?;
        let mut choices = cells(beside(size, cell))
            .filter(|near| area_at(areas, *near) != Some(own))
            .fold(0_u64, |all, near| all | 1 << near);
        while let Some(near) = random.pick(choices) {
            choices &= !(1 << near);
            let new = area_at(areas, near)?;
            let slot_index = usize::try_from(cell).ok()?;
            *areas.get_mut(slot_index)? = new;
            if connected(size, areas, own) {
                return Some(());
            }
            *areas.get_mut(slot_index)? = own;
        }
    }
    None
}

fn members(areas: &[u8], area: u8) -> u64 {
    (0_u32..)
        .zip(areas)
        .filter(|(_, of)| **of == area)
        .fold(0, |all, (cell, _)| all | 1 << cell)
}

fn connected(size: u32, areas: &[u8], area: u8) -> bool {
    let all = members(areas, area);
    let mut reached = all.isolate_lowest_one();
    loop {
        let next = cells(reached).fold(reached, |set, cell| set | beside(size, cell)) & all;
        if next == reached {
            return all != 0 && reached == all;
        }
        reached = next;
    }
}

/// No area of a single cell, except one on the small board, and none that fills the board.
fn shapes_fit(size: u32, areas: &[u8]) -> bool {
    let side = usize::try_from(size).unwrap_or(0);
    let sizes: Vec<u32> = (0_u8..)
        .take(side)
        .map(|area| members(areas, area).count_ones())
        .collect();
    let single = sizes.iter().filter(|count| **count == 1).count();
    single <= usize::from(size == 6) && sizes.iter().all(|count| *count <= 3 * size)
}

/// A checked board for the case that no try worked, turned and mirrored by chance.
fn spare(size: u8, random: &mut Random) -> Vec<u8> {
    let board: &[u8] = match size {
        6 => SPARE_6,
        7 => SPARE_7,
        _ => SPARE_8,
    };
    let side = usize::from(size);
    let turn = random.below(8);
    (0..side * side)
        .map(|cell| {
            let (mut row, mut column) = (cell / side, cell % side);
            if turn & 1 != 0 {
                row = side - 1 - row;
            }
            if turn & 2 != 0 {
                column = side - 1 - column;
            }
            if turn & 4 != 0 {
                std::mem::swap(&mut row, &mut column);
            }
            board
                .get(row * side + column)
                .map_or(0, |letter| letter.wrapping_sub(b'a'))
        })
        .collect()
}

const SPARE_6: &[u8] = b"bbbaaabbbbcadbbccaddeeccfeeeccfeeeee";
const SPARE_7: &[u8] = b"caaaaabcaeaaabceeaaddcceedddeeeeeedfffegggfeeeggg";
const SPARE_8: &[u8] = b"aaaaabccaaaeabcceeeeeccceeeeddfceegggfffhggfffffhggfffffhgffffff";

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::panic, clippy::expect_used)]
mod tests;
