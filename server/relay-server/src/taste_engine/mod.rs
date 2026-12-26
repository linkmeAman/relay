//! Pure versioned arithmetic for weekly matching (ADR-065).

pub const ENGINE_VERSION: u32 = 1;
pub const MAX_PEOPLE: usize = 100_000;
/// Larger rounds take minutes and cannot be stopped once started.
pub const MAX_ROUND_PEOPLE: usize = 1_000;
pub const MAX_CARDS: usize = 1_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum Error {
    #[error("invalid input size")]
    Size,
    #[error("round exceeds the people limit")]
    RoundTooLarge,
    #[error("invalid counts")]
    InvalidCount,
    #[error("allowed relation is asymmetric")]
    Asymmetric,
    #[error("arithmetic overflow")]
    Overflow,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Answer {
    Like,
    Pass,
    None,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Counts {
    pub likes: u128,
    pub answers: u128,
}

fn add(a: u128, b: u128) -> Result<u128, Error> {
    a.checked_add(b).ok_or(Error::Overflow)
}
fn mul(a: u128, b: u128) -> Result<u128, Error> {
    a.checked_mul(b).ok_or(Error::Overflow)
}

pub fn expected(card: Counts, person: Counts, total: Counts) -> Result<i64, Error> {
    let Counts {
        likes: g,
        answers: a,
    } = total;
    if a > (MAX_PEOPLE as u128) * (MAX_CARDS as u128)
        || card.answers > MAX_PEOPLE as u128
        || person.answers > MAX_CARDS as u128
        || g > a
        || [card, person].iter().any(|c| {
            c.likes > c.answers || c.answers > a || c.likes > g || c.answers - c.likes > a - g
        })
    {
        return Err(Error::InvalidCount);
    }
    // A card and a person can overlap in at most one answer.
    if add(card.answers, person.answers)? > add(a, 1)?
        || add(card.likes, person.likes)? > add(g, 1)?
        || add(card.answers - card.likes, person.answers - person.likes)? > add(a - g, 1)?
    {
        return Err(Error::InvalidCount);
    }
    if g == 0 {
        return Ok(200);
    }
    if g == a {
        return Ok(9800);
    }
    let other = a - g;
    let num = mul(
        mul(
            add(mul(card.likes, a)?, mul(10, g)?)?,
            add(mul(person.likes, a)?, mul(10, g)?)?,
        )?,
        other,
    )?;
    let den = mul(
        mul(
            add(mul(card.answers - card.likes, a)?, mul(10, other)?)?,
            add(mul(person.answers - person.likes, a)?, mul(10, other)?)?,
        )?,
        g,
    )?;
    let numerator = add(add(mul(20_000, num)?, num)?, den)?;
    let denominator = mul(2, add(num, den)?)?;
    Ok((numerator / denominator).clamp(200, 9800) as i64)
}

pub struct Snapshot {
    answers: Vec<Vec<Answer>>,
    deviations: Vec<Vec<i16>>,
    cards: Vec<Counts>,
    people: Vec<Counts>,
    total: Counts,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Pair {
    pub score: i64,
    pub shared: usize,
    pub shared_likes: usize,
    pub eligible: bool,
}

impl Snapshot {
    pub fn card_counts(&self) -> &[Counts] {
        &self.cards
    }
    pub fn person_counts(&self) -> &[Counts] {
        &self.people
    }
    pub fn total_counts(&self) -> Counts {
        self.total
    }

    /// The caller must sort people by UUID bytes and supply cards in deck order;
    /// the engine cannot verify either ordering.
    pub fn new(answers: Vec<Vec<Answer>>) -> Result<Self, Error> {
        let width = answers.first().map_or(0, Vec::len);
        if answers.len() > MAX_PEOPLE
            || width > MAX_CARDS
            || answers.iter().any(|row| row.len() != width)
        {
            return Err(Error::Size);
        }
        let mut cards = vec![Counts::default(); width];
        let mut people = vec![Counts::default(); answers.len()];
        let mut total = Counts::default();
        for (u, row) in answers.iter().enumerate() {
            for (c, answer) in row.iter().enumerate() {
                if *answer != Answer::None {
                    for count in [&mut cards[c], &mut people[u], &mut total] {
                        count.answers = add(count.answers, 1)?;
                        if *answer == Answer::Like {
                            count.likes = add(count.likes, 1)?;
                        }
                    }
                }
            }
        }
        let mut deviations = Vec::with_capacity(answers.len());
        for (u, row) in answers.iter().enumerate() {
            let mut values = Vec::with_capacity(width);
            for (c, answer) in row.iter().enumerate() {
                let value = match answer {
                    Answer::None => 0,
                    Answer::Like | Answer::Pass => {
                        let base: i64 = if *answer == Answer::Like { 10_000 } else { 0 };
                        base.checked_sub(expected(cards[c], people[u], total)?)
                            .ok_or(Error::Overflow)?
                    }
                };
                values.push(i16::try_from(value).map_err(|_| Error::Overflow)?);
            }
            deviations.push(values);
        }
        Ok(Self {
            answers,
            deviations,
            cards,
            people,
            total,
        })
    }

    pub fn deviation(&self, u: usize, c: usize) -> Result<i64, Error> {
        self.deviations
            .get(u)
            .and_then(|row| row.get(c))
            .copied()
            .map(i64::from)
            .ok_or(Error::Size)
    }

    pub fn pair(&self, u: usize, v: usize, allowed: bool) -> Result<Pair, Error> {
        let left = self.answers.get(u).ok_or(Error::Size)?;
        let right = self.answers.get(v).ok_or(Error::Size)?;
        let mut sum = 0_i64;
        let mut shared = 0_usize;
        let mut shared_likes = 0_usize;
        for (c, (&a, &b)) in left.iter().zip(right).enumerate() {
            if a != Answer::None && b != Answer::None {
                shared = shared.checked_add(1).ok_or(Error::Overflow)?;
                if a == Answer::Like && b == Answer::Like {
                    shared_likes = shared_likes.checked_add(1).ok_or(Error::Overflow)?;
                }
                let product = self
                    .deviation(u, c)?
                    .checked_mul(self.deviation(v, c)?)
                    .ok_or(Error::Overflow)?;
                sum = sum.checked_add(product).ok_or(Error::Overflow)?;
            }
        }
        let denominator = i64::try_from(shared)
            .map_err(|_| Error::Overflow)?
            .checked_add(100)
            .ok_or(Error::Overflow)?;
        let score = sum
            .checked_mul(1000)
            .ok_or(Error::Overflow)?
            .div_euclid(denominator);
        Ok(Pair {
            score,
            shared,
            shared_likes,
            eligible: u != v && allowed && shared >= 20 && shared_likes >= 3,
        })
    }

    pub fn shared_likes(&self, u: usize, v: usize) -> Result<Vec<usize>, Error> {
        let left = self.answers.get(u).ok_or(Error::Size)?;
        let right = self.answers.get(v).ok_or(Error::Size)?;
        let mut ranked: Vec<(usize, u128, u128)> = Vec::new();
        for (c, (&a, &b)) in left.iter().zip(right).enumerate() {
            if a != Answer::Like || b != Answer::Like {
                continue;
            }
            let numerator = add(
                mul(self.cards[c].likes, self.total.answers)?,
                mul(10, self.total.likes)?,
            )?;
            let denominator = add(self.cards[c].answers, 10)?;
            let mut pos = ranked.len();
            for (i, &(_, other_num, other_den)) in ranked.iter().enumerate() {
                if mul(numerator, other_den)? < mul(other_num, denominator)? {
                    pos = i;
                    break;
                }
            }
            ranked.insert(pos, (c, numerator, denominator));
            ranked.truncate(3);
        }
        // The specification does not define an error for fewer than three likes; return those available.
        Ok(ranked.into_iter().map(|(c, _, _)| c).collect())
    }
}

#[derive(Clone, Debug)]
pub struct SplitMix64(u64);
impl SplitMix64 {
    pub fn new(seed: u64) -> Self {
        Self(seed)
    }
    pub fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e3779b97f4a7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d049bb133111eb);
        z ^ (z >> 31)
    }
    pub fn below(&mut self, n: u64) -> Result<u64, Error> {
        if n == 0 {
            return Err(Error::Size);
        }
        let r = ((1_u128 << 64) % u128::from(n)) as u64;
        loop {
            let x = self.next_u64();
            if x <= u64::MAX - r {
                return Ok(x % n);
            }
        }
    }
    pub fn shuffle<T>(&mut self, items: &mut [T]) -> Result<(), Error> {
        if items.len() > MAX_PEOPLE {
            return Err(Error::Size);
        }
        for i in (1..items.len()).rev() {
            let n = u64::try_from(i.checked_add(1).ok_or(Error::Overflow)?)
                .map_err(|_| Error::Overflow)?;
            let j = usize::try_from(self.below(n)?).map_err(|_| Error::Overflow)?;
            items.swap(i, j);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;

pub mod pairing;
pub mod round;

#[cfg(test)]
mod round_tests;
