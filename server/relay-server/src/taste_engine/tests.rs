#![allow(clippy::unwrap_used)]
use super::*;
use serde_json::Value;

fn snapshot(rows: &[&str]) -> Snapshot {
    Snapshot::new(
        rows.iter()
            .map(|row| {
                row.bytes()
                    .map(|b| match b {
                        b'L' => Answer::Like,
                        b'P' => Answer::Pass,
                        b'.' => Answer::None,
                        _ => Answer::None,
                    })
                    .collect()
            })
            .collect(),
    )
    .unwrap()
}

// taste-engine-v1 §Arithmetic and §Round: prototype vectors match the specified formulas.
#[test]
fn arithmetic_and_round_prototype_vectors() {
    let fixture: Value = serde_json::from_str(include_str!("vectors.json")).unwrap();
    let cases = fixture["cases"].as_array().unwrap();
    let random = &cases[0];
    let mut rng = SplitMix64::new(random["input"]["seed"].as_str().unwrap().parse().unwrap());
    for value in random["expected"]["first_three_u64"].as_array().unwrap() {
        assert_eq!(
            rng.next_u64(),
            value.as_str().unwrap().parse::<u64>().unwrap()
        );
    }
    let mut items: Vec<usize> = (0..10).collect();
    SplitMix64::new(42).shuffle(&mut items).unwrap();
    assert_eq!(
        serde_json::json!(items),
        random["expected"]["shuffle_0_to_9_with_a_fresh_generator"]
    );
    let chance = &cases[1];
    for (row, result) in chance["input"]["rows"]
        .as_array()
        .unwrap()
        .iter()
        .zip(chance["expected"]["e_q"].as_array().unwrap())
    {
        let n: Vec<u128> = row
            .as_array()
            .unwrap()
            .iter()
            .map(|x| u128::from(x.as_u64().unwrap()))
            .collect();
        assert_eq!(
            expected(
                Counts {
                    likes: n[0],
                    answers: n[1]
                },
                Counts {
                    likes: n[2],
                    answers: n[3]
                },
                Counts {
                    likes: n[4],
                    answers: n[5]
                }
            )
            .unwrap(),
            result.as_i64().unwrap()
        );
    }
    let case = &cases[2];
    let rows: Vec<&str> = case["input"]["answers"]
        .as_array()
        .unwrap()
        .iter()
        .map(|x| x.as_str().unwrap())
        .collect();
    let s = snapshot(&rows);
    for u in 0..rows.len() {
        for c in 0..rows[0].len() {
            assert_eq!(
                s.deviation(u, c).unwrap(),
                case["expected"]["surprise"][u][c].as_i64().unwrap()
            );
        }
        for v in 0..rows.len() {
            let p = s.pair(u, v, true).unwrap();
            assert_eq!(p.score, case["expected"]["score"][u][v].as_i64().unwrap());
            assert_eq!(
                p.shared as u64,
                case["expected"]["shared"][u][v].as_u64().unwrap()
            );
            assert_eq!(
                p.shared_likes as u64,
                case["expected"]["shared_likes"][u][v].as_u64().unwrap()
            );
            assert_eq!(p.score, s.pair(v, u, true).unwrap().score);
        }
    }
    // This negative result has a remainder and therefore proves floor, not truncation.
    assert_eq!(s.pair(0, 2, true).unwrap().score, -749_635_677);
}

// taste-engine-v1 §Golden example: score, eligibility and deck-position tie break.
#[test]
fn golden_example() {
    let s = snapshot(&["LLLLLLLLLLLLLLLLLLLL", "LLLLLLLLLLLLLLLLLLLL"]);
    assert_eq!(
        s.total_counts(),
        Counts {
            likes: 40,
            answers: 40
        }
    );
    assert_eq!(
        s.card_counts()[0],
        Counts {
            likes: 2,
            answers: 2
        }
    );
    assert_eq!(
        s.person_counts()[0],
        Counts {
            likes: 20,
            answers: 20
        }
    );
    assert_eq!(s.deviation(0, 0).unwrap(), 200);
    assert_eq!(
        s.pair(0, 1, true).unwrap(),
        Pair {
            score: 6_666_666,
            shared: 20,
            shared_likes: 20,
            eligible: true
        }
    );
    assert_eq!(s.shared_likes(0, 1).unwrap(), vec![0, 1, 2]);
}

// taste-engine-v1 §Arithmetic: both clamps, degenerate totals and eligibility boundaries.
#[test]
fn arithmetic_boundaries() {
    let count = |likes, answers| Counts { likes, answers };
    assert_eq!(expected(count(0, 5), count(0, 5), count(0, 25)), Ok(200));
    assert_eq!(expected(count(5, 5), count(5, 5), count(25, 25)), Ok(9800));
    assert_eq!(
        expected(count(0, 60), count(0, 50), count(700, 2700)),
        Ok(200)
    );
    assert_eq!(
        expected(count(60, 60), count(50, 50), count(2000, 2700)),
        Ok(9800)
    );
    assert_eq!(
        expected(count(6, 5), count(0, 5), count(2, 25)),
        Err(Error::InvalidCount)
    );
    let s = snapshot(&[
        "LLLPPPPPPPPPPPPPPPPP",
        "LLLPPPPPPPPPPPPPPPPP",
        "LLPPPPPPPPPPPPPPPPPP",
        "LLLPPPPPPPPPPPPPPPP.",
    ]);
    assert!(s.pair(0, 1, true).unwrap().eligible);
    assert!(!s.pair(0, 2, true).unwrap().eligible);
    assert!(!s.pair(0, 3, true).unwrap().eligible);
    assert!(!s.pair(0, 1, false).unwrap().eligible);
    assert!(!s.pair(0, 0, true).unwrap().eligible);
}

// taste-engine-v1 §Pairing: ratios are cross-multiplied, ties follow deck order.
#[test]
fn pairing_shared_like_order() {
    let s = snapshot(&["LLLL", "LLLL", "LPLP", "L..P"]);
    assert_eq!(s.shared_likes(0, 1).unwrap(), vec![3, 1, 2]);
    assert_eq!(
        snapshot(&["LL..", "LL.."]).shared_likes(0, 1).unwrap(),
        vec![0, 1]
    );
    let s = snapshot(&[
        "L.LLL", "LL.LL", "LPL.L", "P.PPL", "PLPL.", ".P..P", "LPL.P", "LPL..",
    ]);
    assert_eq!(s.shared_likes(0, 1), Ok(vec![4, 3, 0]));
    assert_eq!(s.shared_likes(1, 0), Ok(vec![4, 3, 0]));
}

// taste-engine-v1 §Round: known seed and a deliberately rejected first draw.
#[test]
fn round_random_rejection_and_bounds() {
    assert_eq!(SplitMix64::new(0).next_u64(), 16_294_208_416_658_607_535);
    let n = (1_u64 << 63) + 1;
    assert_eq!(
        SplitMix64::new(3_453_682_501_520_545_093).below(n),
        Ok(9_223_372_036_854_775_808)
    );
    assert_eq!(
        SplitMix64::new(3_030_375_423_906_679_887).below(n),
        Ok(520_385_730_651_450_090)
    );
    let mut draws = SplitMix64::new(42);
    assert!(draws.next_u64() > u64::MAX - (((1_u128 << 64) % u128::from(n)) as u64));
    let second = draws.next_u64();
    assert_eq!(SplitMix64::new(42).below(n), Ok(second % n));
    let mut rng = SplitMix64::new(123);
    for n in [1, 2, 3, 10, n, u64::MAX] {
        for _ in 0..100 {
            assert!(rng.below(n).unwrap() < n);
        }
    }
    assert_eq!(rng.below(0), Err(Error::Size));
}

// taste-engine-v1 §Arithmetic: invalid dimensions and maximum counts never wrap.
#[test]
fn arithmetic_input_limits() {
    assert!(matches!(
        Snapshot::new(vec![vec![Answer::None], vec![]]),
        Err(Error::Size)
    ));
    assert!(matches!(
        Snapshot::new(vec![vec![Answer::None; MAX_CARDS + 1]]),
        Err(Error::Size)
    ));
    assert!(matches!(
        Snapshot::new(vec![vec![]; MAX_PEOPLE + 1]),
        Err(Error::Size)
    ));
    assert_eq!(snapshot(&["L"]).pair(0, 1, true), Err(Error::Size));
    let result = expected(
        Counts {
            likes: 50_000,
            answers: 100_000,
        },
        Counts {
            likes: 500,
            answers: 1_000,
        },
        Counts {
            likes: 50_000_000,
            answers: 100_000_000,
        },
    );
    assert_eq!(result, Ok(5000));
}

#[test]
fn expected_count_boundaries_and_rounding() {
    let count = |(likes, answers)| Counts { likes, answers };
    for (card, person, total) in [
        ((6, 6), (0, 0), (5, 10)),
        ((0, 6), (0, 0), (5, 10)),
        ((3, 2), (0, 0), (5, 10)),
        ((0, 0), (0, 0), (3, 2)),
        ((2, 5), (3, 5), (4, 8)),
        ((4, 4), (3, 3), (5, 10)),
        ((0, 4), (0, 3), (5, 10)),
        ((0, 1), (0, 1001), (1000, 1_000_000)),
        ((0, 100_001), (0, 1), (1000, 1_000_000)),
        ((0, 1), (0, 1), (1, 100_000_001)),
    ] {
        assert_eq!(
            expected(count(card), count(person), count(total)),
            Err(Error::InvalidCount)
        );
    }
    assert_eq!(
        expected(count((1, 2)), count((1, 4)), count((1, 8))),
        Ok(2363)
    );
    let s = snapshot(&["LP"]);
    assert_eq!(s.deviation(0, 0), Ok(4545));
    assert_eq!(s.deviation(0, 1), Ok(-4545));
}

#[test]
fn maximum_dimensions_and_score() {
    assert!(Snapshot::new(vec![vec![Answer::None; MAX_CARDS]]).is_ok());
    assert!(Snapshot::new(vec![vec![]; MAX_PEOPLE]).is_ok());
    let mut rng = SplitMix64::new(0);
    assert_eq!(rng.shuffle(&mut vec![0; MAX_PEOPLE]), Ok(()));
    assert_eq!(rng.shuffle(&mut vec![0; MAX_PEOPLE + 1]), Err(Error::Size));
    let s = Snapshot::new(vec![vec![Answer::Like; MAX_CARDS]; 2]).unwrap();
    assert_eq!(s.pair(0, 1, true).unwrap().score, 36_363_636);
}

#[test]
fn shared_likes_cross_multiplication() {
    assert_eq!(
        snapshot(&["LLL", "LLL", ".PP", ".LL", ".LP", ".LP"]).shared_likes(0, 1),
        Ok(vec![2, 1, 0])
    );
}
