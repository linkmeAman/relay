//! Round computation from a durable snapshot (ADR-065).

use crate::taste_engine::{self, Answer, Snapshot, round};
use serde::{Deserialize, Serialize};
use sqlx::types::Uuid;
use std::future::Future;

#[derive(Debug, thiserror::Error)]
pub enum RoundError {
    #[error("matching is off or the owner account list is empty")]
    Unavailable,
    #[error("expected round {0}")]
    Expected(i64),
    #[error("round is already reserved or its lease is still active")]
    Busy,
    #[error("the reserved round uses a different engine version or trial setting")]
    Incompatible,
    #[error("round needs between 2 and 1000 eligible people")]
    Size,
    #[error("round lease was lost")]
    Fence,
    #[error("round computation failed")]
    Compute,
    #[error("round storage unavailable")]
    Storage,
    #[error("random source unavailable")]
    Random,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RoundSummary {
    pub people: usize,
    pub pairs: usize,
    pub completed: bool,
}

pub struct Reservation {
    pub number: i64,
    pub owner: Uuid,
    pub fence: i64,
    pub seed: u64,
    pub trial: bool,
    pub snapshot: RoundSnapshot,
}

pub enum ReserveResult {
    Completed,
    Reserved(Reservation),
}

pub trait RoundRepository: Send + Sync {
    fn reserve(
        &self,
        number: i64,
        trial: bool,
        seed: Result<u64, RoundError>,
        owner: Uuid,
    ) -> impl Future<Output = Result<ReserveResult, RoundError>> + Send;
    fn save(
        &self,
        reservation: Reservation,
        round: round::Round,
    ) -> impl Future<Output = Result<RoundSummary, RoundError>> + Send;
    fn discard(
        &self,
        number: i64,
        owner: Uuid,
        fence: i64,
    ) -> impl Future<Output = Result<(), RoundError>> + Send;
}

pub trait RoundRandom: Send + Sync {
    fn seed(&self) -> Result<u64, RoundError>;
}

pub struct RoundService<R, S, I> {
    repository: R,
    random: S,
    ids: I,
}

impl<R: RoundRepository, S: RoundRandom, I: relay_domain::IdGenerator + Send + Sync>
    RoundService<R, S, I>
{
    pub fn new(repository: R, random: S, ids: I) -> Self {
        Self {
            repository,
            random,
            ids,
        }
    }

    pub async fn run(&self, number: i64, trial: bool) -> Result<RoundSummary, RoundError> {
        let reservation = match self
            .repository
            .reserve(number, trial, self.random.seed(), self.ids.new_id())
            .await?
        {
            ReserveResult::Completed => {
                return Ok(RoundSummary {
                    people: 0,
                    pairs: 0,
                    completed: true,
                });
            }
            ReserveResult::Reserved(reservation) => reservation,
        };
        let snapshot = reservation.snapshot.clone();
        let seed = reservation.seed;
        let trial = reservation.trial;
        let round = match tokio::task::spawn_blocking(move || snapshot.compute(seed, trial)).await {
            Ok(Ok(round)) => round,
            _ => {
                self.repository
                    .discard(reservation.number, reservation.owner, reservation.fence)
                    .await?;
                return Err(RoundError::Compute);
            }
        };
        let (number, owner, fence) = (reservation.number, reservation.owner, reservation.fence);
        match self.repository.save(reservation, round).await {
            Err(RoundError::Compute) => {
                self.repository.discard(number, owner, fence).await?;
                Err(RoundError::Compute)
            }
            other => other,
        }
    }
}

/// One membership's complete input to a round. This contains private taste data.
#[derive(Clone, Serialize, Deserialize)]
pub struct RoundPerson {
    pub user: Uuid,
    pub membership: Uuid,
    pub generation: i64,
    pub language: String,
    pub city: String,
    pub intent: String,
    pub answers: Vec<RoundAnswer>,
    pub wait: u64,
    pub disallowed: Vec<Uuid>,
}

#[derive(Clone, Copy, Serialize, Deserialize)]
pub enum RoundAnswer {
    Like,
    Pass,
    None,
}

/// Cards are in deck order; people are sorted by user UUID bytes.
#[derive(Clone, Serialize, Deserialize)]
pub struct RoundSnapshot {
    pub cards: Vec<Uuid>,
    pub people: Vec<RoundPerson>,
}

impl RoundSnapshot {
    pub fn compute(&self, seed: u64, trial: bool) -> Result<round::Round, taste_engine::Error> {
        if self.people.len() > taste_engine::MAX_ROUND_PEOPLE {
            return Err(taste_engine::Error::RoundTooLarge);
        }
        if self.people.len() < 2
            || self.people.windows(2).any(|p| p[0].user >= p[1].user)
            || self
                .people
                .iter()
                .any(|p| p.answers.len() != self.cards.len())
        {
            return Err(taste_engine::Error::Size);
        }
        let answers = self
            .people
            .iter()
            .map(|person| {
                person
                    .answers
                    .iter()
                    .map(|answer| match answer {
                        RoundAnswer::Like => Answer::Like,
                        RoundAnswer::Pass => Answer::Pass,
                        RoundAnswer::None => Answer::None,
                    })
                    .collect()
            })
            .collect();
        let snapshot = Snapshot::new(answers)?;
        let waits: Vec<_> = self.people.iter().map(|p| p.wait).collect();
        round::run(&snapshot, &waits, seed, trial, |a, b| {
            let (a, b) = (&self.people[a], &self.people[b]);
            a.language == b.language
                && a.city == b.city
                && (a.intent == "open" || b.intent == "open" || a.intent == b.intent)
                && !a.disallowed.contains(&b.user)
                && !b.disallowed.contains(&a.user)
        })
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, Ordering};

    struct FixedRandom;
    impl RoundRandom for FixedRandom {
        fn seed(&self) -> Result<u64, RoundError> {
            Ok(1)
        }
    }

    struct FakeRepository {
        snapshot: RoundSnapshot,
        completed: bool,
        discarded: AtomicBool,
        saved: AtomicBool,
    }

    impl RoundRepository for FakeRepository {
        async fn reserve(
            &self,
            number: i64,
            trial: bool,
            seed: Result<u64, RoundError>,
            owner: Uuid,
        ) -> Result<ReserveResult, RoundError> {
            if self.completed {
                return Ok(ReserveResult::Completed);
            }
            Ok(ReserveResult::Reserved(Reservation {
                number,
                owner,
                fence: 1,
                seed: seed?,
                trial,
                snapshot: self.snapshot.clone(),
            }))
        }

        async fn save(
            &self,
            reservation: Reservation,
            round: round::Round,
        ) -> Result<RoundSummary, RoundError> {
            self.saved.store(true, Ordering::SeqCst);
            Ok(RoundSummary {
                people: reservation.snapshot.people.len(),
                pairs: round.pairs.len(),
                completed: false,
            })
        }

        async fn discard(&self, _: i64, _: Uuid, _: i64) -> Result<(), RoundError> {
            self.discarded.store(true, Ordering::SeqCst);
            Ok(())
        }
    }

    #[tokio::test]
    async fn run_completes_and_discards_failed_computation() {
        let person = |id| RoundPerson {
            user: Uuid::from_u128(id),
            membership: Uuid::from_u128(id),
            generation: 0,
            language: "en".into(),
            city: "city".into(),
            intent: "open".into(),
            answers: vec![RoundAnswer::Like; 20],
            wait: 0,
            disallowed: vec![],
        };
        let snapshot = RoundSnapshot {
            cards: (1..=20).map(Uuid::from_u128).collect(),
            people: vec![person(1), person(2)],
        };
        let repo = FakeRepository {
            snapshot: snapshot.clone(),
            completed: false,
            discarded: AtomicBool::new(false),
            saved: AtomicBool::new(false),
        };
        let service = RoundService::new(repo, FixedRandom, relay_domain::UuidV7Generator);
        assert_eq!(service.run(1, false).await.unwrap().pairs, 1);
        assert!(service.repository.saved.load(Ordering::SeqCst));

        let repo = FakeRepository {
            snapshot: snapshot.clone(),
            completed: true,
            discarded: AtomicBool::new(false),
            saved: AtomicBool::new(false),
        };
        let service = RoundService::new(repo, FixedRandom, relay_domain::UuidV7Generator);
        assert!(service.run(1, false).await.unwrap().completed);
        assert!(!service.repository.saved.load(Ordering::SeqCst));

        let mut invalid = snapshot;
        invalid.people[0].answers.pop();
        let repo = FakeRepository {
            snapshot: invalid,
            completed: false,
            discarded: AtomicBool::new(false),
            saved: AtomicBool::new(false),
        };
        let service = RoundService::new(repo, FixedRandom, relay_domain::UuidV7Generator);
        assert!(matches!(
            service.run(1, false).await,
            Err(RoundError::Compute)
        ));
        assert!(service.repository.discarded.load(Ordering::SeqCst));
        assert!(!service.repository.saved.load(Ordering::SeqCst));
    }

    #[test]
    fn snapshot_pairs_only_compatible_people() {
        let person = |id, city: &str| RoundPerson {
            user: Uuid::from_u128(id),
            membership: Uuid::from_u128(id),
            generation: 0,
            language: "en".into(),
            city: city.into(),
            intent: "open".into(),
            answers: vec![RoundAnswer::Like; 20],
            wait: 0,
            disallowed: vec![],
        };
        let mut snapshot = RoundSnapshot {
            cards: (1..=20).map(Uuid::from_u128).collect(),
            people: vec![person(1, "pune"), person(2, "pune")],
        };
        assert_eq!(snapshot.compute(1, false).unwrap().pairs.len(), 1);
        snapshot.people[1].city = "delhi".into();
        assert!(snapshot.compute(1, false).unwrap().pairs.is_empty());
        snapshot.people[1].city = "pune".into();
        snapshot.people[0].disallowed.push(Uuid::from_u128(2));
        assert!(snapshot.compute(1, false).unwrap().pairs.is_empty());
    }
}
