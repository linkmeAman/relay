use super::*;
use crate::campfire::{Hint, check, hint};
use std::collections::{BTreeMap, BTreeSet};

fn puzzle(id: PuzzleId) -> Puzzle {
    super::puzzle(id).unwrap()
}

#[test]
fn rejects_invalid_puzzle_ids() {
    for id in [
        PuzzleId::Daily {
            year: 0,
            month: 1,
            day: 1,
        },
        PuzzleId::Daily {
            year: 2025,
            month: 1,
            day: 1,
        },
        PuzzleId::Daily {
            year: 2200,
            month: 1,
            day: 1,
        },
        PuzzleId::Daily {
            year: 2026,
            month: 2,
            day: 30,
        },
        PuzzleId::Practice { number: 0, size: 6 },
        PuzzleId::Practice { number: 1, size: 5 },
        PuzzleId::Practice { number: 1, size: 9 },
    ] {
        assert!(
            matches!(super::puzzle(id), Err(CoreError::InvalidInput)),
            "{id}"
        );
    }
}

fn letters(id: &str) -> String {
    let areas = puzzle(id.parse().unwrap()).areas;
    areas.iter().map(|area| char::from(b'a' + area)).collect()
}

/// Every solution, found without the masks of the code under test: tries each column in each
/// row and asks `check`.
fn brute_force(p: &Puzzle, fires: &mut Vec<u8>, found: &mut Vec<Vec<u8>>, limit: usize) {
    if limit != 0 && found.len() >= limit {
        return;
    }
    let row = u8::try_from(fires.len()).unwrap();
    if row == p.size {
        if check(p, fires).solved {
            found.push(fires.clone());
        }
        return;
    }
    for column in 0..p.size {
        fires.push(row * p.size + column);
        if check(p, fires).conflicts.is_empty() {
            brute_force(p, fires, found, limit);
        }
        fires.pop();
    }
}

fn has_multiple_without_night(p: &Puzzle) -> bool {
    let plain = Puzzle {
        id: p.id,
        size: p.size,
        areas: p.areas.clone(),
        night: Night::Clear,
    };
    let mut found = Vec::new();
    brute_force(&plain, &mut Vec::new(), &mut found, 2);
    found.len() > 1
}

fn assert_good(p: &Puzzle) {
    let size = u32::from(p.size);
    assert_eq!(p.areas.len(), usize::from(p.size) * usize::from(p.size));
    assert!(p.areas.iter().all(|area| *area < p.size), "{}", p.id);
    for area in 0..p.size {
        assert!(connected(size, &p.areas, area), "{} area {area}", p.id);
    }
    assert!(shapes_fit(size, &p.areas), "{}", p.id);
    let mut found = Vec::new();
    brute_force(p, &mut Vec::new(), &mut found, 0);
    assert_eq!(found.len(), 1, "{}", p.id);
    assert!(
        Board::new(size, &p.areas, &p.night).solvable_by_logic(),
        "{}",
        p.id
    );
}

#[test]
fn every_day_of_2027_and_2028_has_a_good_puzzle() {
    let mut total = 0_usize;
    let mut spares = 0_usize;
    for year in 2027..=2028 {
        for month in 1..=12 {
            for day in 1..=31 {
                let id = PuzzleId::Daily { year, month, day };
                if !id.valid() {
                    continue;
                }
                total += 1;
                let p = puzzle(id);
                assert_good(&p);
                let expected = night_kind(days_since_2026(year, month, day));
                let cells = p.size * p.size;
                match (expected, &p.night) {
                    (NightKind::Clear, Night::Clear) => {}
                    (NightKind::Rain, Night::Rain(wet)) => {
                        assert!((3..=6).contains(&wet.len()), "{id}");
                        let unique: BTreeSet<u8> = wet.iter().copied().collect();
                        assert_eq!(unique.len(), wet.len(), "{id}");
                        assert!(wet.iter().all(|c| *c < cells), "{id}");
                        assert!(has_multiple_without_night(&p), "{id}");
                    }
                    (NightKind::Wind, Night::Wind(_)) => {
                        assert!(has_multiple_without_night(&p), "{id}");
                    }
                    (NightKind::Smoke, Night::Smoke(smoking)) => {
                        assert!((1..=3).contains(&smoking.len()), "{id}");
                        let unique: BTreeSet<u8> = smoking.iter().copied().collect();
                        assert_eq!(unique.len(), smoking.len(), "{id}");
                        assert!(smoking.iter().all(|c| *c < cells), "{id}");
                        assert!(has_multiple_without_night(&p), "{id}");
                    }
                    (_, Night::Clear) => spares += 1,
                    (exp, got) => panic!("{id}: expected {exp:?}, got {got:?}"),
                }
            }
        }
    }
    assert_eq!(total, 365 + 366);
    assert!(spares * 100 <= total, "too many spares: {spares}/{total}");
}

#[test]
fn night_order_has_all_four_per_group_and_never_repeats() {
    assert_eq!(days_since_2026(2026, 1, 1), 0);
    assert_eq!(days_since_2026(2026, 3, 1), 59);
    assert_eq!(days_since_2026(2027, 1, 1), 365);
    assert_eq!(days_since_2026(2028, 2, 29), 789);
    assert_eq!(days_since_2026(2028, 3, 1), 790);
    assert_eq!(
        days_since_2026(2100, 3, 1),
        days_since_2026(2100, 2, 28) + 1
    );

    let mut prev: Option<NightKind> = None;
    for group in 0..500_u32 {
        let mut seen = BTreeSet::new();
        for offset in 0..4_u32 {
            let kind = night_kind(group * 4 + offset);
            assert_ne!(
                prev,
                Some(kind),
                "repeated kind at day {}",
                group * 4 + offset
            );
            prev = Some(kind);
            seen.insert(kind);
        }
        assert_eq!(seen.len(), 4, "group {group} missing a kind");
    }
}

#[test]
fn practice_puzzles_are_good() {
    for size in 6..=8 {
        for number in (1..=150).chain([48_213, 99_999_999]) {
            let p = puzzle(PuzzleId::Practice { number, size });
            assert_eq!(p.size, size);
            assert_eq!(p.night, Night::Clear);
            assert_good(&p);
        }
    }
}

#[test]
fn no_puzzle_comes_near_the_limit_of_tries() {
    for size in 6..=8 {
        for number in 1..=150 {
            let mut random = Random(seed(PuzzleId::Practice { number, size }));
            let tries = (1..=BOARDS)
                .find(|_| attempt(u32::from(size), NightKind::Clear, &mut random).is_some());
            assert!(tries.unwrap() < BOARDS, "{number}-{size}");
        }
    }
}

#[test]
fn the_spare_boards_are_good_in_all_eight_positions() {
    let mut seen = BTreeSet::new();
    for size in 6..=8 {
        for start in 0..60 {
            let id = PuzzleId::Practice { number: 1, size };
            let areas = spare(size, &mut Random(start));
            seen.insert((size, areas.clone()));
            assert_good(&Puzzle {
                id,
                size,
                areas,
                night: Night::Clear,
            });
        }
    }
    assert_eq!(seen.len(), 24);
}

#[test]
fn the_board_grows_towards_the_weekend() {
    // 28 December 2026 is a Monday.
    for (id, size) in [
        ("d-2026-12-28", 6),
        ("d-2026-12-29", 6),
        ("d-2026-12-30", 6),
        ("d-2026-12-31", 7),
        ("d-2027-01-01", 7),
        ("d-2027-01-02", 7),
        ("d-2027-01-03", 8),
        ("d-2028-02-29", 6),
        ("d-2028-03-05", 8),
    ] {
        assert_eq!(puzzle(id.parse().unwrap()).size, size, "{id}");
    }
}

/// Never change these: phones with different versions of Relay must agree.
#[test]
fn known_puzzles_stay_the_same() {
    for (id, board) in [
        (
            "p-48213-7",
            "ccbbaaaccbbddaccdddddeccddddeccdddfggcgddfggggggf",
        ),
        ("p-1-6", "bbbaaabbbbcadbbccaddeeccfeeeccfeeeee"),
        (
            "p-1-8",
            "aaaaabccaaaeabcceeeeeccceeeeddfceegggfffhggfffffhggfffffhgffffff",
        ),
    ] {
        assert_eq!(letters(id), board, "{id}");
    }

    for (id, board, night) in [
        (
            "d-2027-01-01",
            "bbddaaabdddaacbbdddacddddddeffddedefffgeeefffggee",
            Night::Smoke(vec![25, 40]),
        ),
        (
            "d-2027-01-02",
            "aaabbbbaaadbbbccadbbbfdddeeefddgeeefffgeeefffggee",
            Night::Wind(Slope::Rising),
        ),
        (
            "d-2027-01-03",
            "cccccbaaccccbbbbccccbgggcccdbgggeccddgggefffggggffhhggggfhhhhggg",
            Night::Clear,
        ),
        (
            "d-2027-01-07",
            "cbbbbaacbbbbaaccbbbbaccbbbbdcceeggdfceeeggfgggggg",
            Night::Rain(vec![1, 8, 12, 14, 21, 37]),
        ),
    ] {
        let p = puzzle(id.parse().unwrap());
        let got: String = p.areas.iter().map(|area| char::from(b'a' + area)).collect();
        assert_eq!(got, board, "{id}");
        assert_eq!(p.night, night, "{id}");
    }
}

#[test]
fn confine_does_not_drop_smoke_cells_when_unit_extends_outside() {
    // Row 0 has open cells inside smoke at (1, 1) = 7 and outside at (0, 5) = 5.
    // Confine must not eliminate smoke cells such as (2, 2) = 14.
    let areas: Vec<u8> = (0..36).map(|i| u8::try_from(i / 6).unwrap()).collect();
    let board = Board::new(6, &areas, &Night::Smoke(vec![7]));
    let mut state = board.start();
    assert_eq!(board.next_fire(&mut state), None);
    assert_ne!(state.open & (1_u64 << 14), 0);
}

#[test]
fn hints_lead_from_the_empty_board_to_the_solution() {
    for size in 6..=8 {
        for number in 1..=20 {
            let p = puzzle(PuzzleId::Practice { number, size });
            let mut fires = Vec::new();
            for _ in 0..size {
                match hint(&p, &fires) {
                    Some(Hint::Place(cell)) => fires.push(cell),
                    other => panic!("{other:?} on {}", p.id),
                }
            }
            assert!(check(&p, &fires).solved);
            assert_eq!(hint(&p, &fires), None);
        }
    }
}

#[test]
fn hints_work_for_each_night() {
    let sample = |wanted: NightKind| -> Puzzle {
        for day in 1..=31 {
            let id = PuzzleId::Daily {
                year: 2027,
                month: 1,
                day,
            };
            if id.valid() && night_kind(days_since_2026(2027, 1, day)) == wanted {
                let p = puzzle(id);
                let matches = matches!(
                    (wanted, &p.night),
                    (NightKind::Clear, Night::Clear)
                        | (NightKind::Rain, Night::Rain(_))
                        | (NightKind::Wind, Night::Wind(_))
                        | (NightKind::Smoke, Night::Smoke(_))
                );
                if matches {
                    return p;
                }
            }
        }
        panic!("no sample found for {wanted:?}");
    };

    for kind in [
        NightKind::Clear,
        NightKind::Rain,
        NightKind::Wind,
        NightKind::Smoke,
    ] {
        let p = sample(kind);
        let mut fires = Vec::new();
        for _ in 0..p.size {
            match hint(&p, &fires) {
                Some(Hint::Place(cell)) => fires.push(cell),
                other => panic!("{other:?} on {} ({kind:?})", p.id),
            }
        }
        assert!(check(&p, &fires).solved, "{}", p.id);
        assert_eq!(hint(&p, &fires), None, "{}", p.id);

        match &p.night {
            Night::Rain(wet) => {
                assert_eq!(hint(&p, &[wet[0]]), Some(Hint::Remove(wet[0])));
            }
            Night::Wind(slope) => {
                let (right, wrong) = fires
                    .iter()
                    .copied()
                    .find_map(|r| {
                        let (rr, rc) = (r / p.size, r % p.size);
                        (0..p.size * p.size)
                            .find(|&c| {
                                if c == r || fires.contains(&c) {
                                    return false;
                                }
                                let (cr, cc) = (c / p.size, c % p.size);
                                match slope {
                                    Slope::Falling => rr + cc == cr + rc,
                                    Slope::Rising => rr + rc == cr + cc,
                                }
                            })
                            .map(|w| (r, w))
                    })
                    .unwrap();
                assert_eq!(hint(&p, &[right, wrong]), Some(Hint::Remove(wrong)));
            }
            Night::Smoke(smoking) => {
                assert_eq!(hint(&p, &[smoking[0]]), Some(Hint::Remove(smoking[0])));
                let (sr, sc) = (smoking[0] / p.size, smoking[0] % p.size);
                let wrong = (0..p.size * p.size)
                    .find(|&c| {
                        c != smoking[0]
                            && !fires.contains(&c)
                            && (c / p.size).abs_diff(sr) <= 1
                            && (c % p.size).abs_diff(sc) <= 1
                    })
                    .unwrap();
                assert_eq!(hint(&p, &[wrong]), Some(Hint::Remove(wrong)));
            }
            Night::Clear => {
                let wrong = (0..p.size * p.size).find(|c| !fires.contains(c)).unwrap();
                assert_eq!(hint(&p, &[wrong]), Some(Hint::Remove(wrong)));
            }
        }
    }
}

#[test]
fn a_hint_names_a_wrong_fire_first() {
    let p = puzzle(PuzzleId::Practice { number: 1, size: 6 });
    let Some(Hint::Place(right)) = hint(&p, &[]) else {
        panic!("no first fire")
    };
    let wrong = (0..36)
        .find(|cell| *cell != right && check(&p, &[right, *cell]).conflicts.is_empty())
        .filter(|cell| hint(&p, &[right, *cell]) == Some(Hint::Remove(*cell)));
    assert!(wrong.is_some());
    assert_eq!(hint(&p, &[200]), Some(Hint::Remove(200)));
}

/// The proof behind version 1: run it before the maker is released, in a release build.
#[test]
#[ignore = "checks every daily puzzle until 2199, about a minute in a release build"]
fn every_day_until_the_end_of_2199_has_its_night_and_one_solution() {
    type TimingStats = (u32, u128, u128);
    type NightStats = BTreeMap<(NightKind, u8), TimingStats>;

    let mut ids = Vec::new();
    for year in 2026..=2199 {
        for month in 1..=12 {
            for day in 1..=31 {
                let id = PuzzleId::Daily { year, month, day };
                if id.valid() {
                    ids.push(id);
                }
            }
        }
    }
    assert_eq!(ids.len(), 63_552);
    let days: Vec<(u32, PuzzleId)> = (0_u32..).zip(ids).collect();
    let parts: Vec<NightStats> = std::thread::scope(|scope| {
        let threads: Vec<_> = days
            .chunks(days.len().div_ceil(4))
            .map(|part| {
                scope.spawn(move || {
                    let mut stats: NightStats = BTreeMap::new();
                    for &(days, id) in part {
                        let PuzzleId::Daily { year, month, day } = id else {
                            unreachable!()
                        };
                        assert_eq!(days_since_2026(year, month, day), days, "{id}");
                        let kind = night_kind(days);
                        let started = std::time::Instant::now();
                        let p = puzzle(id);
                        let mut took = started.elapsed().as_micros();
                        if took > 10_000 {
                            // Slow, or only interrupted by another program? Measure it again.
                            for _ in 0..5 {
                                let started = std::time::Instant::now();
                                assert_eq!(puzzle(id), p);
                                took = took.min(started.elapsed().as_micros());
                            }
                        }
                        let own = match &p.night {
                            Night::Clear => NightKind::Clear,
                            Night::Rain(wet) => {
                                assert!((3..=6).contains(&wet.len()), "{id}");
                                NightKind::Rain
                            }
                            Night::Wind(_) => NightKind::Wind,
                            Night::Smoke(smoking) => {
                                assert!((1..=3).contains(&smoking.len()), "{id}");
                                NightKind::Smoke
                            }
                        };
                        // The way out would be a clear night: it is never needed.
                        assert_eq!(own, kind, "{id}");
                        assert_good(&p);
                        assert_eq!(
                            has_multiple_without_night(&p),
                            kind != NightKind::Clear,
                            "{id}"
                        );
                        let entry: &mut TimingStats = stats.entry((kind, p.size)).or_default();
                        entry.0 += 1;
                        entry.1 += took;
                        entry.2 = entry.2.max(took);
                    }
                    stats
                })
            })
            .collect();
        threads.into_iter().map(|t| t.join().unwrap()).collect()
    });
    let mut all: NightStats = BTreeMap::new();
    for (key, (days, sum, most)) in parts.into_iter().flatten() {
        let entry = all.entry(key).or_default();
        *entry = (entry.0 + days, entry.1 + sum, entry.2.max(most));
    }
    for ((kind, size), (days, sum, most)) in all {
        println!(
            "{kind:?} {size}: {days} days, mean {} us, most {most} us",
            sum / u128::from(days)
        );
    }
}
