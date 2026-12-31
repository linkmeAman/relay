//! Campfire: one fire in every row, column and camp, and no two fires touch (ADR-076).

mod hint;
mod logic;
mod maker;

pub use hint::{Hint, hint};
pub(crate) use maker::days_since_2026;
pub use maker::puzzle;

use std::{fmt, str::FromStr};

use crate::CoreError;

/// Identifies a daily or practice puzzle.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PuzzleId {
    /// A calendar day's puzzle.
    Daily {
        /// Calendar year.
        year: u16,
        /// Calendar month.
        month: u8,
        /// Day of the month.
        day: u8,
    },
    /// A numbered practice puzzle.
    Practice {
        /// Practice number.
        number: u32,
        /// Board width and height.
        size: u8,
    },
}

impl PuzzleId {
    pub(crate) fn valid(self) -> bool {
        match self {
            Self::Daily { year, month, day } => {
                let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
                let days = match month {
                    1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
                    4 | 6 | 9 | 11 => 30,
                    2 if leap => 29,
                    2 => 28,
                    _ => 0,
                };
                (2026..=2199).contains(&year) && day >= 1 && day <= days
            }
            Self::Practice { number, size } => {
                (1..=99_999_999).contains(&number) && (6..=8).contains(&size)
            }
        }
    }
}

impl fmt::Display for PuzzleId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Daily { year, month, day } => write!(f, "d-{year:04}-{month:02}-{day:02}"),
            Self::Practice { number, size } => write!(f, "p-{number}-{size}"),
        }
    }
}

impl FromStr for PuzzleId {
    type Err = CoreError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let mut parts = s.split('-');
        let id = match (
            parts.next(),
            parts.next(),
            parts.next(),
            parts.next(),
            parts.next(),
        ) {
            (Some("d"), Some(y), Some(m), Some(d), None) => Self::Daily {
                year: y.parse().map_err(|_| CoreError::InvalidInput)?,
                month: m.parse().map_err(|_| CoreError::InvalidInput)?,
                day: d.parse().map_err(|_| CoreError::InvalidInput)?,
            },
            (Some("p"), Some(n), Some(s), None, None) => Self::Practice {
                number: n.parse().map_err(|_| CoreError::InvalidInput)?,
                size: s.parse().map_err(|_| CoreError::InvalidInput)?,
            },
            _ => return Err(CoreError::InvalidInput),
        };
        if id.valid() && id.to_string() == s {
            Ok(id)
        } else {
            Err(CoreError::InvalidInput)
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::panic, clippy::expect_used)]
mod tests {
    use super::PuzzleId;

    #[test]
    fn strict_ids_and_leap_days() {
        for id in [
            "d-2028-02-29",
            "d-2000-01-01",
            "d-2100-02-29",
            "d-2027-2-01",
            "p-01-6",
            "p-1-9",
            "p-0-6",
        ] {
            assert_eq!(id.parse::<PuzzleId>().is_ok(), id == "d-2028-02-29");
        }
        for id in ["d-2026-12-31", "d-2199-12-31", "p-48213-7"] {
            assert_eq!(id.parse::<PuzzleId>().unwrap().to_string(), id);
        }
    }
}

/// Diagonal direction along which wind blows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Slope {
    /// Top-left to bottom-right diagonal.
    Falling,
    /// Bottom-left to top-right diagonal.
    Rising,
}

/// Extra rule for a puzzle's night.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Night {
    /// No extra rule.
    Clear,
    /// Wet cells in row-major order that cannot hold a fire.
    Rain(Vec<u8>),
    /// Diagonal wind direction along which at most one fire may burn.
    Wind(Slope),
    /// Smoking cells in row-major order that hold no fire and need one beside them.
    Smoke(Vec<u8>),
}

/// A puzzle's row-major area map.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Puzzle {
    /// Identifier used to generate the puzzle.
    pub id: PuzzleId,
    /// Board width and height.
    pub size: u8,
    /// Area number for each cell in row-major order.
    pub areas: Vec<u8>,
    /// Extra rule for this puzzle's night.
    pub night: Night,
}

/// Conflicting fire locations, night-rule status, and completion status.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Check {
    /// Conflicting cells in row-major order.
    pub conflicts: Vec<u8>,
    /// Whether a rule of the night is broken right now.
    pub night_broken: bool,
    /// Whether the fires form a complete solution.
    pub solved: bool,
}

/// Check row, column, area, touching and night restrictions.
pub fn check(p: &Puzzle, fires: &[u8]) -> Check {
    let size = usize::from(p.size);
    let cells = size * size;
    if size == 0 || cells > 256 || p.areas.len() != cells {
        return Check {
            conflicts: Vec::new(),
            night_broken: false,
            solved: false,
        };
    }
    let mut marked = vec![false; cells];
    let mut present = vec![false; cells];
    let mut invalid = false;
    for &fire in fires {
        let index = usize::from(fire);
        match (present.get_mut(index), marked.get_mut(index)) {
            (Some(here), Some(mark)) => {
                if *here {
                    *mark = true;
                } else {
                    *here = true;
                }
            }
            _ => invalid = true,
        }
    }
    let wind = match &p.night {
        Night::Wind(slope) => Some(*slope),
        _ => None,
    };
    let mut night_broken = false;
    for a in 0..cells {
        if !present.get(a).copied().unwrap_or(false) {
            continue;
        }
        for b in a + 1..cells {
            if !present.get(b).copied().unwrap_or(false) {
                continue;
            }
            let (ar, ac) = (a / size, a % size);
            let (br, bc) = (b / size, b % size);
            let on_wind = match wind {
                Some(Slope::Falling) => ar + bc == br + ac,
                Some(Slope::Rising) => ar + ac == br + bc,
                None => false,
            };
            if on_wind {
                night_broken = true;
            }
            if ar == br
                || ac == bc
                || p.areas.get(a) == p.areas.get(b)
                || (ar.abs_diff(br) <= 1 && ac.abs_diff(bc) <= 1)
                || on_wind
            {
                if let Some(mark) = marked.get_mut(a) {
                    *mark = true;
                }
                if let Some(mark) = marked.get_mut(b) {
                    *mark = true;
                }
            }
        }
    }
    let all_rows_have_fire = (0..size).all(|r| {
        let row = r * size;
        present
            .get(row..row + size)
            .is_some_and(|slice| slice.iter().any(|&has| has))
    });
    let mut smokes_ok = true;
    match &p.night {
        Night::Clear | Night::Wind(_) => {}
        Night::Rain(wet) => {
            for &cell in wet {
                let index = usize::from(cell);
                if present.get(index).copied().unwrap_or(false)
                    && let Some(mark) = marked.get_mut(index)
                {
                    *mark = true;
                    night_broken = true;
                }
            }
        }
        Night::Smoke(smoking) => {
            for &cell in smoking {
                let si = usize::from(cell);
                if si >= cells {
                    smokes_ok = false;
                    continue;
                }
                if present.get(si).copied().unwrap_or(false)
                    && let Some(mark) = marked.get_mut(si)
                {
                    *mark = true;
                    night_broken = true;
                }
                let (sr, sc) = (si / size, si % size);
                let around: Vec<usize> = (0..cells)
                    .filter(|&f| {
                        f != si
                            && present.get(f).copied().unwrap_or(false)
                            && (f / size).abs_diff(sr) <= 1
                            && (f % size).abs_diff(sc) <= 1
                    })
                    .collect();
                if around.len() >= 2 {
                    night_broken = true;
                    for f in &around {
                        if let Some(mark) = marked.get_mut(*f) {
                            *mark = true;
                        }
                    }
                }
                if around.len() != 1 {
                    smokes_ok = false;
                }
            }
            if !smokes_ok && all_rows_have_fire {
                night_broken = true;
            }
        }
    }
    let conflicts = marked
        .iter()
        .enumerate()
        .filter_map(|(i, &yes)| if yes { u8::try_from(i).ok() } else { None })
        .collect::<Vec<_>>();
    Check {
        night_broken,
        solved: !invalid && conflicts.is_empty() && fires.len() == size && smokes_ok,
        conflicts,
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::panic, clippy::expect_used)]
mod check_tests {
    use super::{Night, Puzzle, PuzzleId, Slope, check};

    fn blank(night: Night) -> Puzzle {
        Puzzle {
            id: PuzzleId::Practice { number: 1, size: 6 },
            size: 6,
            areas: (0..36).collect(),
            night,
        }
    }

    #[test]
    fn finds_each_kind_of_conflict() {
        let mut p = blank(Night::Clear);
        let row = check(&p, &[0, 2]);
        assert_eq!(row.conflicts, vec![0, 2]);
        assert!(!row.night_broken);
        assert_eq!(check(&p, &[0, 12]).conflicts, vec![0, 12]);
        assert_eq!(check(&p, &[0, 7]).conflicts, vec![0, 7]);
        p.areas[14] = p.areas[0];
        assert_eq!(check(&p, &[0, 14]).conflicts, vec![0, 14]);
        assert!(!check(&p, &[0, 0]).solved);
        assert!(!check(&p, &[200]).solved);
        assert!(!check(&p, &[0, 0]).night_broken);
    }

    #[test]
    fn checks_rain_wind_and_smoke_rules() {
        let rain = blank(Night::Rain(vec![1, 8]));
        let wet = check(&rain, &[1, 15]);
        assert_eq!(wet.conflicts, vec![1]);
        assert!(wet.night_broken);
        assert!(!wet.solved);
        let rain_row = check(&rain, &[0, 2]);
        assert_eq!(rain_row.conflicts, vec![0, 2]);
        assert!(!rain_row.night_broken);
        assert!(!check(&rain, &[0, 15]).night_broken);

        let falling = blank(Night::Wind(Slope::Falling));
        let fall_hit = check(&falling, &[0, 14]);
        assert_eq!(fall_hit.conflicts, vec![0, 14]);
        assert!(fall_hit.night_broken);
        let fall_ok = check(&falling, &[2, 12]);
        assert!(fall_ok.conflicts.is_empty());
        assert!(!fall_ok.night_broken);
        let fall_row = check(&falling, &[0, 2]);
        assert_eq!(fall_row.conflicts, vec![0, 2]);
        assert!(!fall_row.night_broken);

        let rising = blank(Night::Wind(Slope::Rising));
        let rise_hit = check(&rising, &[2, 12]);
        assert_eq!(rise_hit.conflicts, vec![2, 12]);
        assert!(rise_hit.night_broken);
        let rise_ok = check(&rising, &[0, 14]);
        assert!(rise_ok.conflicts.is_empty());
        assert!(!rise_ok.night_broken);
        let rise_row = check(&rising, &[0, 2]);
        assert_eq!(rise_row.conflicts, vec![0, 2]);
        assert!(!rise_row.night_broken);

        // Smoking cell at (1, 1) = 7; (0, 0) = 0 and (2, 2) = 14 are both beside it.
        let smoke = blank(Night::Smoke(vec![7]));
        let on_smoke = check(&smoke, &[7]);
        assert_eq!(on_smoke.conflicts, vec![7]);
        assert!(on_smoke.night_broken);
        let two_around = check(&smoke, &[0, 14]);
        assert_eq!(two_around.conflicts, vec![0, 14]);
        assert!(two_around.night_broken);
        let fires = [1, 9, 17, 18, 26, 34];
        let hit = check(&smoke, &fires);
        assert!(hit.conflicts.is_empty());
        assert!(!hit.night_broken);
        assert!(hit.solved);
        // Cell (5, 0) = 30 has no fire beside it: silent before all rows have one, broken once they do.
        let two_smokes = blank(Night::Smoke(vec![7, 30]));
        let partial = check(&two_smokes, &fires[..5]);
        assert!(partial.conflicts.is_empty());
        assert!(!partial.night_broken);
        assert!(!partial.solved);
        let miss = check(&two_smokes, &fires);
        assert!(miss.conflicts.is_empty());
        assert!(miss.night_broken);
        assert!(!miss.solved);
    }
}
