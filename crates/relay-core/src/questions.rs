//! Daily fireside questions: one frozen pair of choices per calendar day.

use std::{fmt, str::FromStr};

use crate::{CoreError, campfire::PuzzleId};

/// The 100 frozen choice pairs in specification order.
pub const PAIRS: [(&str, &str); 100] = [
    ("mountains", "sea"),
    ("tea", "coffee"),
    ("early morning", "late night"),
    ("sweet", "salty"),
    ("train", "plane"),
    ("summer", "winter"),
    ("books", "films"),
    ("pizza", "pasta"),
    ("dogs", "cats"),
    ("city", "village"),
    ("cooking", "ordering in"),
    ("window seat", "aisle seat"),
    ("rain", "snow"),
    ("campfire", "candles"),
    ("pancakes", "waffles"),
    ("board games", "card games"),
    ("singing", "dancing"),
    ("tent", "cabin"),
    ("sunrise", "sunset"),
    ("chocolate", "vanilla"),
    ("map", "just walking"),
    ("apples", "oranges"),
    ("bicycle", "bus"),
    ("museum", "market"),
    ("paper notes", "phone notes"),
    ("comedy", "mystery"),
    ("beach towel", "deck chair"),
    ("popcorn", "crisps"),
    ("long calls", "short messages"),
    ("socks", "barefoot"),
    ("breakfast", "dinner"),
    ("lake", "river"),
    ("guitar", "piano"),
    ("ketchup", "mustard"),
    ("time travel", "teleporting"),
    ("flying", "being invisible"),
    ("dragon", "unicorn"),
    ("robot helper", "talking pet"),
    ("castle", "treehouse"),
    ("space", "deep sea"),
    ("soup", "salad"),
    ("honey", "jam"),
    ("photos", "postcards"),
    ("surprise party", "quiet evening"),
    ("plan everything", "see what happens"),
    ("old songs", "new songs"),
    ("crosswords", "jigsaws"),
    ("hot chocolate", "lemonade"),
    ("forest", "desert"),
    ("balcony", "garden"),
    ("pencil", "pen"),
    ("stairs", "lift"),
    ("scarf", "hat"),
    ("spring", "autumn"),
    ("ice cream", "cake"),
    ("radio", "silence"),
    ("first row", "last row"),
    ("toast", "cereal"),
    ("thunder", "fog"),
    ("stars", "moon"),
    ("juggling", "magic tricks"),
    ("cheese", "olives"),
    ("left side", "right side"),
    ("big backpack", "tiny bag"),
    ("quiz", "puzzle"),
    ("roller coaster", "carousel"),
    ("umbrella", "raincoat"),
    ("cinema", "sofa"),
    ("noodles", "rice"),
    ("fireworks", "lanterns"),
    ("bath", "shower"),
    ("mango", "strawberry"),
    ("kite", "frisbee"),
    ("penguin", "dolphin"),
    ("one long trip", "many short trips"),
    ("whistle", "hum"),
    ("blanket", "jumper"),
    ("postcard wall", "clean wall"),
    ("lighthouse", "windmill"),
    ("peanut butter", "hazelnut spread"),
    ("fresh bread", "fresh coffee smell"),
    ("hide and seek", "tag"),
    ("ferry", "bridge"),
    ("snowman", "sandcastle"),
    ("owl", "fox"),
    ("paint", "clay"),
    ("swimming", "hiking"),
    ("mint", "cinnamon"),
    ("alarm clock", "sunlight"),
    ("karaoke", "concert"),
    ("pyramids", "northern lights"),
    ("hammock", "armchair"),
    ("jazz", "rock"),
    ("to-do list", "good memory"),
    ("popcorn first", "film first"),
    ("cliff view", "valley view"),
    ("secret door", "hidden garden"),
    ("picnic", "restaurant"),
    ("yesterday again", "tomorrow now"),
    ("stay up", "sleep in"),
];

/// A strict calendar date in `2026-01-01..=2199-12-31` (`YYYY-MM-DD`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Day {
    year: u16,
    month: u8,
    day: u8,
}

impl Day {
    /// Construct a validated day using [`PuzzleId`]'s calendar rules.
    pub fn new(year: u16, month: u8, day: u8) -> Result<Self, CoreError> {
        if (PuzzleId::Daily { year, month, day }).valid() {
            Ok(Self { year, month, day })
        } else {
            Err(CoreError::InvalidInput)
        }
    }

    /// Calendar year (`2026..=2199`).
    pub const fn year(self) -> u16 {
        self.year
    }

    /// Calendar month (`1..=12`).
    pub const fn month(self) -> u8 {
        self.month
    }

    /// Day of the month (`1..=31`).
    pub const fn day(self) -> u8 {
        self.day
    }

    pub(crate) fn valid(self) -> bool {
        PuzzleId::Daily {
            year: self.year,
            month: self.month,
            day: self.day,
        }
        .valid()
    }
}

impl fmt::Display for Day {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:04}-{:02}-{:02}", self.year, self.month, self.day)
    }
}

impl FromStr for Day {
    type Err = CoreError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        // Reuse PuzzleId's strict `d-YYYY-MM-DD` parser and calendar bounds.
        let Ok(PuzzleId::Daily { year, month, day }) = format!("d-{s}").parse::<PuzzleId>() else {
            return Err(CoreError::InvalidInput);
        };
        Ok(Self { year, month, day })
    }
}

/// The pair of choices for `day`.
pub fn pair(day: Day) -> (&'static str, &'static str) {
    let days = crate::campfire::days_since_2026(day.year, day.month, day.day);
    let index = usize::try_from(days % 100).unwrap_or(0);
    PAIRS.get(index).copied().unwrap_or(("mountains", "sea"))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::{Day, PAIRS, pair};
    use crate::campfire::days_since_2026;
    use std::collections::HashSet;

    #[test]
    fn the_list_never_changes() {
        let mut hash = 0xcbf29ce484222325_u64;
        for (month, last_day) in [(1, 31), (2, 28), (3, 31), (4, 10)] {
            for day in 1..=last_day {
                let (first, second) = pair(Day::new(2026, month, day).unwrap());
                for byte in first
                    .bytes()
                    .chain(*b"|")
                    .chain(second.bytes())
                    .chain(*b"\n")
                {
                    hash = (hash ^ u64::from(byte)).wrapping_mul(0x100000001b3);
                }
            }
        }
        // If this fails, put the list back; don't change the number.
        assert_eq!(hash, 0x8156db369991ac8e);
    }

    #[test]
    fn list_has_100_different_pairs_of_short_ascii_choices() {
        assert_eq!(PAIRS.len(), 100);
        let unique: HashSet<(&str, &str)> = PAIRS.iter().copied().collect();
        assert_eq!(unique.len(), 100);
        for (first, second) in PAIRS {
            assert!(!first.is_empty() && !second.is_empty());
            assert_ne!(first, second);
            assert!(first.len() <= 24 && second.len() <= 24);
            assert!(first.is_ascii() && second.is_ascii());
            assert!(first.bytes().next().unwrap().is_ascii_lowercase());
            assert!(second.bytes().next().unwrap().is_ascii_lowercase());
        }
    }

    #[test]
    fn strict_days_and_index_across_leap_day_and_range_end() {
        for bad in [
            "2025-12-31",
            "2200-01-01",
            "2100-02-29",
            "2026-2-01",
            "2026-01-1",
            "d-2026-01-01",
            "+2026-01-01",
            "p-1-6",
        ] {
            assert!(bad.parse::<Day>().is_err(), "{bad:?}");
        }
        assert!(Day::new(2025, 12, 31).is_err());
        assert!(Day::new(2200, 1, 1).is_err());
        assert!(Day::new(2100, 2, 29).is_err());
        assert!(Day::new(2028, 2, 29).is_ok());

        let day = |s: &str| s.parse::<Day>().unwrap();
        assert_eq!(pair(day("2026-01-01")), ("mountains", "sea"));
        assert_eq!(pair(day("2026-04-10")), ("stay up", "sleep in"));
        assert_eq!(pair(day("2026-04-11")), ("mountains", "sea"));
        assert_eq!(pair(day("2026-12-31")), ("quiz", "puzzle"));

        // Across leap day 2028-02-29.
        assert_eq!(pair(day("2028-02-28")), PAIRS[88]);
        assert_eq!(pair(day("2028-02-29")), PAIRS[89]);
        assert_eq!(pair(day("2028-03-01")), PAIRS[90]);

        // 2100 is not a leap year.
        assert_eq!(
            days_since_2026(2100, 3, 1) - days_since_2026(2100, 2, 28),
            1
        );

        // End of valid range: 63,551 days after 2026-01-01.
        assert_eq!(pair(day("2199-12-31")), PAIRS[51]);
        assert_eq!(pair(day("2199-12-31")), ("stairs", "lift"));
    }
}
