//! Durable round reservations and atomic introduction writes.
use crate::{
    config::MatchingAccess,
    infrastructure::postgres::{PgTx, conversations::PgConversationRepository},
    modules::{
        conversations::{ContactStopRepository, ConversationRepository, DirectKey},
        taste::rounds::{
            Reservation, ReserveResult, RoundAnswer, RoundError, RoundPerson, RoundRepository,
            RoundSnapshot, RoundSummary,
        },
        uow::EligibilityBarrier,
    },
    taste_engine::{self, round},
};
use relay_domain::{IdGenerator, UserId};
use sqlx::{PgPool, types::Uuid};

pub struct PgRoundRepository<I> {
    pool: PgPool,
    access: MatchingAccess,
    ids: I,
}

impl<I> PgRoundRepository<I> {
    pub fn new(pool: PgPool, access: MatchingAccess, ids: I) -> Self {
        Self { pool, access, ids }
    }

    async fn reserve_fresh(
        &self,
        tx: &mut PgTx,
        number: i64,
        trial: bool,
        seed: Result<u64, RoundError>,
        owner: Uuid,
    ) -> Result<Reservation, RoundError> {
        let other = sqlx::query_scalar!(
            "SELECT EXISTS(SELECT 1 FROM taste_rounds WHERE state = 'reserved') AS \"exists!\""
        )
        .fetch_one(&mut **tx)
        .await
        .map_err(|_| RoundError::Storage)?;
        if other {
            return Err(RoundError::Busy);
        }
        let expected = sqlx::query_scalar!("SELECT COALESCE(max(number), 0)::bigint AS \"number!\" FROM taste_rounds WHERE state = 'completed'")
            .fetch_one(&mut **tx).await.map_err(|_| RoundError::Storage)?.checked_add(1).ok_or(RoundError::Storage)?;
        if number != expected {
            return Err(RoundError::Expected(expected));
        }
        let seed = seed?;
        let own: Vec<Uuid> = self.access.round_accounts().iter().map(|id| id.0).collect();
        let candidates = sqlx::query!("SELECT m.id, m.user_id, m.generation, m.language, m.city, m.intent, COALESCE(w.rounds, 0)::bigint AS \"wait!\" FROM taste_memberships m JOIN users u ON u.id = m.user_id JOIN taste_adult_answers aa ON aa.user_id = m.user_id LEFT JOIN taste_waits w ON w.membership_id = m.id WHERE m.user_id = ANY($1) AND u.deleted_at IS NULL AND u.email_verified_at IS NOT NULL AND aa.answer = 'confirmed' AND m.left_at IS NULL AND NOT m.paused AND m.introductions_enabled AND (SELECT count(*) FROM taste_answers a JOIN taste_cards c ON c.id = a.card_id WHERE a.membership_id = m.id AND a.answer IN ('like', 'pass') AND c.withdrawn_at IS NULL) >= 20 AND NOT EXISTS (SELECT 1 FROM taste_introductions i WHERE (i.user_a = m.user_id OR i.user_b = m.user_id) AND i.closes_at > now()) ORDER BY m.user_id", &own)
            .fetch_all(&mut **tx).await.map_err(|_| RoundError::Storage)?;
        if !(2..=taste_engine::MAX_ROUND_PEOPLE).contains(&candidates.len()) {
            return Err(RoundError::Size);
        }
        let cards = sqlx::query_scalar!(
            "SELECT id FROM taste_cards WHERE withdrawn_at IS NULL ORDER BY position"
        )
        .fetch_all(&mut **tx)
        .await
        .map_err(|_| RoundError::Storage)?;
        if cards.len() > taste_engine::MAX_CARDS {
            return Err(RoundError::Size);
        }
        let mut people = Vec::with_capacity(candidates.len());
        for row in candidates {
            let answers = sqlx::query!("SELECT c.id, a.answer AS \"answer?\" FROM taste_cards c LEFT JOIN taste_answers a ON a.card_id = c.id AND a.membership_id = $1 WHERE c.withdrawn_at IS NULL ORDER BY c.position", row.id)
                .fetch_all(&mut **tx).await.map_err(|_| RoundError::Storage)?;
            if answers.len() != cards.len() || answers.iter().zip(&cards).any(|(a, c)| a.id != *c) {
                return Err(RoundError::Storage);
            }
            people.push(RoundPerson {
                user: row.user_id,
                membership: row.id,
                generation: row.generation,
                language: row.language,
                city: row.city.trim().to_lowercase(),
                intent: row.intent,
                answers: answers
                    .into_iter()
                    .map(|a| match a.answer.as_deref() {
                        Some("like") => RoundAnswer::Like,
                        Some("pass") => RoundAnswer::Pass,
                        _ => RoundAnswer::None,
                    })
                    .collect(),
                wait: u64::try_from(row.wait).map_err(|_| RoundError::Storage)?,
                disallowed: Vec::new(),
            });
        }
        for i in 0..people.len() {
            for j in i + 1..people.len() {
                if !pair_allowed(tx, people[i].user, people[j].user).await? {
                    let (a, b) = (people[i].user, people[j].user);
                    people[i].disallowed.push(b);
                    people[j].disallowed.push(a);
                }
            }
        }
        let version = taste_engine::ENGINE_VERSION.to_string();
        let seed_text = seed.to_string();
        sqlx::query!("INSERT INTO taste_rounds (number, seed, engine_version, trial, state, lease_owner, lease_until, fence, created_at, closes_at) VALUES ($1, $2::text::numeric, $3, $4, 'reserved', $5, now() + interval '10 minutes', 0, now(), now() + interval '144 hours')", number, seed_text, version, trial, owner)
            .execute(&mut **tx).await.map_err(|_| RoundError::Storage)?;
        for person in &people {
            let json = serde_json::to_value((&cards, people.len(), person))
                .map_err(|_| RoundError::Storage)?;
            sqlx::query!("INSERT INTO taste_round_snapshot (round_number, membership_id, generation, snapshot) VALUES ($1, $2, $3, $4)", number, person.membership, person.generation, json)
                .execute(&mut **tx).await.map_err(|_| RoundError::Storage)?;
        }
        Ok(Reservation {
            number,
            owner,
            fence: 0,
            seed,
            trial,
            snapshot: RoundSnapshot { cards, people },
        })
    }
}

/// The stored snapshot, or `None` when no worker can use it any more, for example because a
/// person's row was removed with their data.
async fn stored_snapshot(tx: &mut PgTx, number: i64) -> Result<Option<RoundSnapshot>, RoundError> {
    let rows = sqlx::query_scalar!(
        "SELECT snapshot FROM taste_round_snapshot WHERE round_number = $1 ORDER BY membership_id",
        number
    )
    .fetch_all(&mut **tx)
    .await
    .map_err(|_| RoundError::Storage)?;
    let count = rows.len();
    let mut people = Vec::with_capacity(count);
    let mut cards = None;
    for row in rows {
        let Ok((stored_cards, stored_count, person)) =
            serde_json::from_value::<(Vec<Uuid>, usize, RoundPerson)>(row)
        else {
            return Ok(None);
        };
        if stored_count != count || cards.as_ref().is_some_and(|cards| *cards != stored_cards) {
            return Ok(None);
        }
        cards = Some(stored_cards);
        people.push(person);
    }
    people.sort_by_key(|person| person.user);
    Ok(cards
        .filter(|_| count >= 2)
        .map(|cards| RoundSnapshot { cards, people }))
}

async fn pair_allowed(tx: &mut PgTx, a: Uuid, b: Uuid) -> Result<bool, RoundError> {
    let conversations = PgConversationRepository;
    let a = UserId(a);
    let b = UserId(b);
    if !conversations
        .stops_between(tx, a, b)
        .await
        .map_err(|_| RoundError::Storage)?
        .is_empty()
    {
        return Ok(false);
    }
    let key = DirectKey::new(a, b).map_err(|_| RoundError::Storage)?;
    if conversations
        .find_direct(tx, &key)
        .await
        .map_err(|_| RoundError::Storage)?
        .is_some()
    {
        return Ok(false);
    }
    let (a, b) = if a.0 < b.0 { (a.0, b.0) } else { (b.0, a.0) };
    let prior = sqlx::query_scalar!("SELECT EXISTS(SELECT 1 FROM taste_introductions WHERE user_a = $1 AND user_b = $2 AND membership_a IS NOT NULL AND membership_b IS NOT NULL) AS \"exists!\"", a, b)
        .fetch_one(&mut **tx).await.map_err(|_| RoundError::Storage)?;
    let reported = sqlx::query_scalar!("SELECT EXISTS(SELECT 1 FROM taste_reports WHERE (reporter = $1 AND reported = $2) OR (reporter = $2 AND reported = $1)) AS \"exists!\"", a, b)
        .fetch_one(&mut **tx).await.map_err(|_| RoundError::Storage)?;
    Ok(!prior && !reported)
}

impl<I: IdGenerator + Send + Sync> RoundRepository for PgRoundRepository<I> {
    async fn discard(&self, number: i64, owner: Uuid, fence: i64) -> Result<(), RoundError> {
        sqlx::query!("DELETE FROM taste_rounds WHERE number = $1 AND state = 'reserved' AND lease_owner = $2 AND fence = $3", number, owner, fence)
            .execute(&self.pool).await.map_err(|_| RoundError::Storage)?;
        Ok(())
    }

    async fn reserve(
        &self,
        number: i64,
        trial: bool,
        seed: Result<u64, RoundError>,
        owner: Uuid,
    ) -> Result<ReserveResult, RoundError> {
        if !self.access.enabled() || self.access.round_accounts().is_empty() {
            return Err(RoundError::Unavailable);
        }
        let mut tx = self
            .pool
            .begin_with("BEGIN ISOLATION LEVEL READ COMMITTED")
            .await
            .map_err(|_| RoundError::Storage)?;
        // Serialize creation even when there is no existing round row to lock.
        sqlx::query_scalar!("SELECT pg_advisory_xact_lock(5930492935591555073::bigint)")
            .fetch_one(&mut *tx)
            .await
            .map_err(|_| RoundError::Storage)?;
        let existing = sqlx::query!("SELECT number, state, seed::text AS \"seed!\", engine_version, trial, fence, lease_until <= now() AS \"expired?\" FROM taste_rounds WHERE number = $1 FOR UPDATE", number)
            .fetch_optional(&mut *tx).await.map_err(|_| RoundError::Storage)?;
        if let Some(row) = existing {
            if row.state == "completed" {
                return Ok(ReserveResult::Completed);
            }
            if row.engine_version != taste_engine::ENGINE_VERSION.to_string() || row.trial != trial
            {
                return Err(RoundError::Incompatible);
            }
            if row.expired != Some(true) {
                return Err(RoundError::Busy);
            }
            if let Some(snapshot) = stored_snapshot(&mut tx, number).await? {
                let fence = row.fence.checked_add(1).ok_or(RoundError::Storage)?;
                let seed = row.seed.parse().map_err(|_| RoundError::Storage)?;
                sqlx::query!("UPDATE taste_rounds SET lease_owner = $2, lease_until = now() + interval '10 minutes', fence = $3 WHERE number = $1", number, owner, fence)
                    .execute(&mut *tx).await.map_err(|_| RoundError::Storage)?;
                tx.commit().await.map_err(|_| RoundError::Storage)?;
                return Ok(ReserveResult::Reserved(Reservation {
                    number,
                    owner,
                    fence,
                    seed,
                    trial,
                    snapshot,
                }));
            }
            // Nobody can finish this reservation, so it starts over as if it had never existed.
            sqlx::query!(
                "DELETE FROM taste_rounds WHERE number = $1 AND state = 'reserved'",
                number
            )
            .execute(&mut *tx)
            .await
            .map_err(|_| RoundError::Storage)?;
        }
        let fresh = self
            .reserve_fresh(&mut tx, number, trial, seed, owner)
            .await;
        // Every refusal comes before the first write, so committing it only keeps the deletion
        // above. After a storage error nothing is kept and the next run tries again.
        if !matches!(fresh, Err(RoundError::Storage)) {
            tx.commit().await.map_err(|_| RoundError::Storage)?;
        }
        fresh.map(ReserveResult::Reserved)
    }

    async fn save(
        &self,
        reservation: Reservation,
        mut result: round::Round,
    ) -> Result<RoundSummary, RoundError> {
        let mut tx = self
            .pool
            .begin_with("BEGIN ISOLATION LEVEL READ COMMITTED")
            .await
            .map_err(|_| RoundError::Storage)?;
        PgConversationRepository
            .lock_exclusive(&mut tx)
            .await
            .map_err(|_| RoundError::Storage)?;
        let lease = sqlx::query!("SELECT state, lease_owner, fence FROM taste_rounds WHERE number = $1 FOR UPDATE /* round save */", reservation.number)
            .fetch_optional(&mut *tx).await.map_err(|_| RoundError::Storage)?;
        let lease = lease.ok_or(RoundError::Fence)?;
        if lease.state != "reserved"
            || lease.lease_owner != Some(reservation.owner)
            || lease.fence != reservation.fence
        {
            return Err(RoundError::Fence);
        }
        // The exclusive barrier excludes eligibility changes; plain reads do not block message sends.
        let mut nicknames = Vec::with_capacity(reservation.snapshot.people.len());
        for person in &reservation.snapshot.people {
            let member = sqlx::query!("SELECT m.nickname FROM taste_memberships m JOIN users u ON u.id = m.user_id JOIN taste_adult_answers aa ON aa.user_id = m.user_id WHERE m.id = $1 AND m.user_id = $2 AND u.deleted_at IS NULL AND u.email_verified_at IS NOT NULL AND m.left_at IS NULL AND NOT m.paused AND m.introductions_enabled AND m.generation = $3 AND aa.answer = 'confirmed' AND (SELECT count(*) FROM taste_answers a JOIN taste_cards c ON c.id = a.card_id WHERE a.membership_id = m.id AND a.answer IN ('like', 'pass') AND c.withdrawn_at IS NULL) >= 20 AND NOT EXISTS (SELECT 1 FROM taste_introductions i WHERE (i.user_a = m.user_id OR i.user_b = m.user_id) AND i.closes_at > now())", person.membership, person.user, person.generation)
                .fetch_optional(&mut *tx).await.map_err(|_| RoundError::Storage)?;
            nicknames.push(if self.access.may_join_round(UserId(person.user)) {
                member.map(|m| m.nickname)
            } else {
                None
            });
        }
        let mut allowed = Vec::with_capacity(result.pairs.len());
        for pair in &result.pairs {
            let a = &reservation.snapshot.people[pair.a];
            let b = &reservation.snapshot.people[pair.b];
            let cards: Vec<Uuid> = pair
                .shared_likes
                .iter()
                .map(|index| {
                    reservation
                        .snapshot
                        .cards
                        .get(*index)
                        .copied()
                        .ok_or(RoundError::Compute)
                })
                .collect::<Result<_, _>>()?;
            let shared = sqlx::query!("SELECT count(*)::bigint AS \"answers!\", count(*) FILTER (WHERE a.answer = 'like' AND b.answer = 'like' AND c.id = ANY($3))::bigint AS \"shown!\" FROM taste_cards c JOIN taste_answers a ON a.card_id = c.id AND a.membership_id = $1 AND a.answer IN ('like', 'pass') JOIN taste_answers b ON b.card_id = c.id AND b.membership_id = $2 AND b.answer IN ('like', 'pass') WHERE c.withdrawn_at IS NULL", a.membership, b.membership, &cards)
                .fetch_one(&mut *tx).await.map_err(|_| RoundError::Storage)?;
            allowed.push(
                shared.answers >= 20
                    && shared.shown == cards.len() as i64
                    && nicknames[pair.a].is_some()
                    && nicknames[pair.b].is_some()
                    && pair_allowed(&mut tx, a.user, b.user).await?,
            );
        }
        let valid: Vec<_> = result
            .pairs
            .iter()
            .zip(allowed)
            .filter_map(|(p, allowed)| allowed.then_some((p.a, p.b)))
            .collect();
        round::invalidate(&mut result, |a, b| valid.contains(&(a, b)))
            .map_err(|_| RoundError::Compute)?;
        let completed_at =
            sqlx::query_scalar!("SELECT clock_timestamp() AS \"at!\" /* round completion */")
                .fetch_one(&mut *tx)
                .await
                .map_err(|_| RoundError::Storage)?;
        for pair in &result.pairs {
            let a = &reservation.snapshot.people[pair.a];
            let b = &reservation.snapshot.people[pair.b];
            let a_name = nicknames[pair.a].as_deref().ok_or(RoundError::Storage)?;
            let b_name = nicknames[pair.b].as_deref().ok_or(RoundError::Storage)?;
            let id = self.ids.new_id();
            sqlx::query!("INSERT INTO taste_introductions (id, round_number, user_a, user_b, membership_a, membership_b, created_at, closes_at) VALUES ($1, $2, $3, $4, $5, $6, $7::timestamptz, $7::timestamptz + interval '144 hours')", id, reservation.number, a.user, b.user, a.membership, b.membership, completed_at)
                .execute(&mut *tx).await.map_err(|_| RoundError::Storage)?;
            for (user, other, member, name) in [
                (a.user, b.user, a.membership, b_name),
                (b.user, a.user, b.membership, a_name),
            ] {
                sqlx::query!("INSERT INTO taste_introduction_sides (introduction_id, round_number, membership_id, user_id, other_user_id, other_nickname) VALUES ($1, $2, $3, $4, $5, $6)", id, reservation.number, member, user, other, name)
                    .execute(&mut *tx).await.map_err(|_| RoundError::Storage)?;
            }
            let group = match pair.group {
                round::Group::Taste => "taste",
                round::Group::Random => "random",
                round::Group::Removed => return Err(RoundError::Compute),
            };
            let score = pair.score;
            sqlx::query!("INSERT INTO taste_introduction_scores (introduction_id, membership_a, membership_b, trial_group, score) VALUES ($1, $2, $3, $4, $5)", id, a.membership, b.membership, group, score)
                .execute(&mut *tx).await.map_err(|_| RoundError::Storage)?;
            for (position, card) in pair.shared_likes.iter().enumerate() {
                let card = reservation
                    .snapshot
                    .cards
                    .get(*card)
                    .ok_or(RoundError::Compute)?;
                let position = i16::try_from(position + 1).map_err(|_| RoundError::Compute)?;
                sqlx::query!("INSERT INTO taste_introduction_likes (introduction_id, position, card_id) VALUES ($1, $2, $3) /* round save */", id, position, card)
                    .execute(&mut *tx).await.map_err(|_| RoundError::Storage)?;
            }
        }
        for (person, wait) in reservation.snapshot.people.iter().zip(&result.wait) {
            let wait = i64::try_from(*wait).map_err(|_| RoundError::Compute)?;
            sqlx::query!("INSERT INTO taste_waits (membership_id, rounds) SELECT id, $2 FROM taste_memberships WHERE id = $1 ON CONFLICT (membership_id) DO UPDATE SET rounds = EXCLUDED.rounds", person.membership, wait)
                .execute(&mut *tx).await.map_err(|_| RoundError::Storage)?;
        }
        sqlx::query!("UPDATE taste_rounds SET state = 'completed', completed_at = $2::timestamptz, closes_at = $2::timestamptz + interval '144 hours', lease_owner = NULL, lease_until = NULL WHERE number = $1", reservation.number, completed_at)
            .execute(&mut *tx).await.map_err(|_| RoundError::Storage)?;
        sqlx::query!(
            "DELETE FROM taste_round_snapshot WHERE round_number = $1",
            reservation.number
        )
        .execute(&mut *tx)
        .await
        .map_err(|_| RoundError::Storage)?;
        tx.commit().await.map_err(|_| RoundError::Storage)?;
        Ok(RoundSummary {
            people: reservation.snapshot.people.len(),
            pairs: result.pairs.len(),
            completed: false,
        })
    }
}
