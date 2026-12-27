#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Reserving, computing and saving a Memes round, and its command (`ADR-065`, `ADR-069`).
#[path = "common/database.rs"]
mod database;

use relay_domain::{UserId, UuidV7Generator};
use relay_server::{
    config::{DatabaseConfig, MatchingAccess},
    infrastructure::postgres::{
        self, conversations::PgConversationRepository, taste::PgTasteRepository,
        taste_rounds::PgRoundRepository,
    },
    modules::{
        conversations::{ContactStop, ContactStopReason, ContactStopRepository},
        taste::{
            TasteRemovalRepository,
            rounds::{
                Reservation, ReserveResult, RoundError, RoundRandom, RoundRepository, RoundService,
            },
        },
        uow::EligibilityBarrier,
    },
    taste_engine::round::{Group, Round},
};
use sqlx::{AssertSqlSafe, PgPool};
use std::{sync::Arc, time::Duration};

use uuid::Uuid;

type Repo = PgRoundRepository<UuidV7Generator>;

/// People 1 to `people` like cards 1 to `cards`, may all meet, and are the owner's accounts.
struct World {
    _container: database::Guard,
    url: String,
    pool: PgPool,
    repo: Arc<Repo>,
}

fn person(number: u128) -> Uuid {
    Uuid::from_u128(number)
}

fn access(own: &[u128], testers: &[u128]) -> MatchingAccess {
    let list = |people: &[u128]| {
        let ids: Vec<_> = people.iter().map(|n| person(*n).to_string()).collect();
        Some(ids.join(","))
    };
    MatchingAccess::from_env(|key| match key {
        "RELAY_MATCHING" => Some("true".into()),
        "RELAY_MATCHING_OWN_ACCOUNTS" => list(own),
        "RELAY_MATCHING_TESTERS" => list(testers),
        _ => None,
    })
    .unwrap()
}

/// Puts the IDs of a person and of the other one into a statement.
fn between(statement: &str, me: u128, other: u128) -> String {
    statement
        .replace("$me", &format!("'{}'", person(me)))
        .replace("$other", &format!("'{}'", person(other)))
}

struct FixedRandom;
impl RoundRandom for FixedRandom {
    fn seed(&self) -> Result<u64, RoundError> {
        Ok(42)
    }
}

impl World {
    async fn start(people: u128, cards: i32) -> Self {
        let (container, url) = database::start().await;
        let config =
            DatabaseConfig::from_env(|key| (key == "RELAY_DATABASE_URL").then(|| url.clone()))
                .unwrap();
        let pool = postgres::connect_pool(&config).await.unwrap();
        postgres::run_migrations(&pool).await.unwrap();
        let own: Vec<_> = (1..=people).collect();
        let repo = PgRoundRepository::new(pool.clone(), access(&own, &[]), UuidV7Generator);
        let world = Self {
            _container: container,
            url,
            pool,
            repo: Arc::new(repo),
        };
        for n in own {
            world.sql(&between(&format!(
                "INSERT INTO users (id, handle, email, password_hash, email_verified_at) VALUES ($me, 'person{n}', 'person{n}@example.test', 'hash', now());
                 INSERT INTO taste_adult_answers (user_id, answer, answered_at) VALUES ($me, 'confirmed', now());
                 INSERT INTO taste_memberships (id, user_id, nickname, city, language, intent, humour_tags, consent_version, consented_at, introductions_enabled, paused, generation, joined_at)
                 VALUES ($me, $me, 'Person', ' City ', 'en', 'open', '{{}}', '1', now(), true, false, 0, now())"
            ), n, n)).await;
        }
        world.sql(&format!(
            "INSERT INTO taste_cards (id, position, language, description, picture_hash, rights_record)
             SELECT lpad(to_hex(100 + n), 32, '0')::uuid, n, 'en', 'card', '\\x00', 'test' FROM generate_series(1, {cards}) n;
             INSERT INTO taste_answers (membership_id, card_id, answer, answered_at)
             SELECT m.id, c.id, 'like', now() FROM taste_memberships m, taste_cards c"
        )).await;
        world
    }

    async fn sql(&self, statements: &str) {
        sqlx::raw_sql(AssertSqlSafe(statements.to_owned()))
            .execute(&self.pool)
            .await
            .unwrap();
    }

    async fn count(&self, from: &str) -> i64 {
        sqlx::query_scalar(AssertSqlSafe(format!("SELECT count(*) FROM {from}")))
            .fetch_one(&self.pool)
            .await
            .unwrap()
    }

    async fn waits(&self) -> Vec<i64> {
        sqlx::query_scalar("SELECT rounds FROM taste_waits ORDER BY membership_id")
            .fetch_all(&self.pool)
            .await
            .unwrap()
    }

    async fn refused(&self, number: i64, trial: bool) -> RoundError {
        match self
            .repo
            .reserve(number, trial, Ok(1), Uuid::now_v7())
            .await
        {
            Err(error) => error,
            Ok(_) => panic!("the round must be refused"),
        }
    }

    /// What a new worker reserves and computes.
    async fn reserve(&self, number: i64, trial: bool, seed: u64) -> (Reservation, Round) {
        let reserved = self
            .repo
            .reserve(number, trial, Ok(seed), Uuid::now_v7())
            .await;
        let ReserveResult::Reserved(reservation) = reserved.unwrap() else {
            panic!("the round is already completed")
        };
        let round = reservation
            .snapshot
            .compute(reservation.seed, reservation.trial)
            .unwrap();
        (reservation, round)
    }

    /// Computes the next round, returns how many pairs it has and gives the number back.
    async fn possible_pairs(&self) -> usize {
        let (reservation, round) = self.reserve(1, false, 42).await;
        self.repo
            .discard(reservation.number, reservation.owner, reservation.fence)
            .await
            .unwrap();
        round.pairs.len()
    }

    async fn lease_expires(&self) {
        self.sql("UPDATE taste_rounds SET lease_until = now() - interval '1 second' WHERE state = 'reserved'").await;
    }

    async fn until_barrier(&self, mode: &str, granted: bool) {
        tokio::time::timeout(Duration::from_secs(30), async {
            while !sqlx::query_scalar::<_, bool>("SELECT EXISTS(SELECT 1 FROM (SELECT * FROM pg_locks WHERE pid IN (SELECT pid FROM pg_stat_activity WHERE datname = current_database())) AS scoped_locks WHERE locktype = 'advisory' AND classid::bigint >> 16 = 21069 AND mode = $1 AND granted = $2)")
                .bind(mode)
                .bind(granted)
                .fetch_one(&self.pool)
                .await
                .unwrap()
            {
                tokio::task::yield_now().await;
            }
        })
        .await
        .unwrap();
    }

    fn service(&self, people: u128) -> RoundService<Repo, FixedRandom, UuidV7Generator> {
        let own: Vec<_> = (1..=people).collect();
        let repo = PgRoundRepository::new(self.pool.clone(), access(&own, &[]), UuidV7Generator);
        RoundService::new(repo, FixedRandom, UuidV7Generator)
    }
}

#[tokio::test]
async fn a_round_needs_the_switch_and_takes_only_the_owners_accounts() {
    let world = World::start(4, 20).await;
    let reserve = async |access: MatchingAccess| {
        PgRoundRepository::new(world.pool.clone(), access, UuidV7Generator)
            .reserve(1, false, Ok(1), Uuid::now_v7())
            .await
    };
    for closed in [MatchingAccess::default(), access(&[], &[])] {
        assert!(matches!(
            reserve(closed).await,
            Err(RoundError::Unavailable)
        ));
    }
    assert!(
        MatchingAccess::from_env(
            |key| (key == "RELAY_MATCHING_OWN_ACCOUNTS").then(|| "invalid".into())
        )
        .is_err()
    );
    // Person 3 is a tester and person 4 is not listed at all.
    assert!(matches!(
        reserve(access(&[1], &[3])).await,
        Err(RoundError::Size)
    ));
    let Ok(ReserveResult::Reserved(reservation)) = reserve(access(&[1, 2], &[3])).await else {
        panic!()
    };
    let people = &reservation.snapshot.people;
    assert!(people.iter().map(|p| p.user).eq([person(1), person(2)]));
    assert!(people.iter().all(|p| p.city == "city"));
}

#[tokio::test]
async fn a_takeover_resumes_the_same_round_and_fences_the_old_worker() {
    let world = World::start(2, 20).await;
    let (old, first) = world.reserve(1, true, 17).await;
    assert_eq!(first.pairs.len(), 1);
    assert!(matches!(world.refused(1, true).await, RoundError::Busy));
    world.lease_expires().await;
    world
        .sql("UPDATE taste_rounds SET engine_version = 'different'")
        .await;
    assert!(matches!(
        world.refused(1, true).await,
        RoundError::Incompatible
    ));
    world
        .sql("UPDATE taste_rounds SET engine_version = '1'")
        .await;
    assert!(matches!(
        world.refused(1, false).await,
        RoundError::Incompatible
    ));
    let (new, second) = world.reserve(1, true, 19).await;
    assert_eq!((new.seed, new.fence), (17, old.fence + 1));
    assert_eq!(first.pairs, second.pairs);
    assert!(matches!(
        world.repo.save(old, first).await,
        Err(RoundError::Fence)
    ));
    let summary = world.repo.save(new, second).await.unwrap();
    assert_eq!((summary.people, summary.pairs), (2, 1));
    assert_eq!(world.count("taste_rounds WHERE trial").await, 1);
    assert!(matches!(
        world.repo.reserve(1, false, Ok(0), Uuid::now_v7()).await,
        Ok(ReserveResult::Completed)
    ));
    assert!(matches!(
        world.refused(3, false).await,
        RoundError::Expected(2)
    ));
}

#[tokio::test]
async fn a_crashed_round_with_an_unusable_snapshot_starts_over_with_the_same_number() {
    let world = World::start(3, 20).await;
    for (number, damage, people) in [
        (
            1,
            "UPDATE taste_round_snapshot SET snapshot = '{}' WHERE membership_id = $me",
            3,
        ),
        (2, "DELETE FROM taste_memberships WHERE id = $me", 2),
    ] {
        let (old, late) = world.reserve(number, false, 17).await;
        world.sql(&between(damage, 1, 2)).await;
        world.lease_expires().await;
        let (new, round) = world.reserve(number, false, 24).await;
        assert_eq!((new.seed, new.snapshot.people.len()), (24, people));
        assert!(matches!(
            world.repo.save(old, late).await,
            Err(RoundError::Fence)
        ));
        assert_eq!(world.count("taste_introductions").await, 0);
        assert_eq!(world.repo.save(new, round).await.unwrap().pairs, 1);
        assert_eq!(
            world.count("taste_rounds WHERE state = 'completed'").await,
            number
        );
        world.sql("DELETE FROM taste_introductions").await;
    }
}

#[tokio::test]
async fn deleting_a_person_clears_snapshot_references_and_the_round_finishes() {
    let world = World::start(3, 20).await;
    for other in [2, 3] {
        world.sql(&between("INSERT INTO contact_stops (from_user, to_user, reason) VALUES ($me, $other, 'block')", 1, other)).await;
    }
    let (reservation, round) = world.reserve(1, false, 17).await;
    assert_eq!(
        reservation
            .snapshot
            .people
            .iter()
            .filter(|p| p.disallowed.contains(&person(1)))
            .count(),
        2
    );
    world.sql(&between("UPDATE users SET deleted_at = now(), email = NULL, password_hash = NULL WHERE id = $me", 1, 2)).await;
    let mut tx = world.pool.begin().await.unwrap();
    PgConversationRepository.lock_shared(&mut tx).await.unwrap();
    sqlx::query("SELECT id FROM users WHERE id = $1 FOR NO KEY UPDATE")
        .bind(person(1))
        .fetch_one(&mut *tx)
        .await
        .unwrap();
    PgTasteRepository
        .remove_all(&mut tx, UserId(person(1)))
        .await
        .unwrap();
    assert_eq!(
        PgTasteRepository
            .left_over(&mut tx, UserId(person(1)))
            .await
            .unwrap(),
        0
    );
    tx.commit().await.unwrap();
    let references: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM taste_round_snapshot WHERE (snapshot #> '{2,disallowed}') ? $1",
    )
    .bind(person(1).to_string())
    .fetch_one(&world.pool)
    .await
    .unwrap();
    assert_eq!(references, 0);
    assert_eq!(world.repo.save(reservation, round).await.unwrap().pairs, 1);
}

#[tokio::test]
async fn a_crashed_round_with_one_person_left_fails_and_is_no_longer_reserved() {
    let world = World::start(3, 20).await;
    let (old, late) = world.reserve(1, false, 17).await;
    world
        .sql(&between(
            "DELETE FROM taste_memberships WHERE id IN ($me, $other)",
            1,
            2,
        ))
        .await;
    world.lease_expires().await;
    assert!(matches!(world.refused(1, false).await, RoundError::Size));
    assert_eq!(world.count("taste_rounds").await, 0);
    assert_eq!(world.count("taste_round_snapshot").await, 0);
    assert!(matches!(
        world.repo.save(old, late).await,
        Err(RoundError::Fence)
    ));
}

#[tokio::test]
async fn a_change_by_either_person_before_the_save_drops_the_pair_and_both_wait() {
    // `$shown` are the cards both would see, `$first` is one of them.
    const CHANGES: [&str; 7] = [
        "UPDATE taste_memberships SET paused = true, generation = generation + 1 WHERE id = $me",
        "UPDATE taste_memberships SET left_at = now(), generation = generation + 1 WHERE id = $me",
        "INSERT INTO contact_stops (from_user, to_user, reason) VALUES ($me, $other, 'block')",
        "UPDATE taste_answers SET answer = 'pass' WHERE membership_id = $me AND card_id = $first",
        "UPDATE taste_answers SET answer = 'skip' WHERE membership_id = $me AND card_id IN (SELECT id FROM taste_cards WHERE id NOT IN ($shown) LIMIT 2)",
        "UPDATE taste_cards SET withdrawn_at = now() WHERE id = $first",
        "UPDATE taste_cards SET withdrawn_at = now() WHERE id IN (SELECT id FROM taste_cards WHERE id NOT IN ($shown) LIMIT 2)",
    ];
    let world = World::start(2, 21).await;
    let mut number = 0;
    for (me, other) in [(1, 2), (2, 1)] {
        for change in CHANGES {
            number += 1;
            let (reservation, round) = world.reserve(number, false, 42).await;
            let shown: Vec<_> = round.pairs[0]
                .shared_likes
                .iter()
                .map(|index| format!("'{}'", reservation.snapshot.cards[*index]))
                .collect();
            let change = between(change, me, other)
                .replace("$first", &shown[0])
                .replace("$shown", &shown.join(","));
            world.sql(&change).await;
            let summary = world.repo.save(reservation, round).await.unwrap();
            assert_eq!((summary.people, summary.pairs), (2, 0), "{change}");
            assert_eq!(world.waits().await, [number, number], "{change}");
            assert_eq!(world.count("taste_introductions").await, 0, "{change}");
            world
                .sql(
                    "UPDATE taste_memberships SET paused = false, left_at = NULL;
                     DELETE FROM contact_stops;
                     UPDATE taste_answers SET answer = 'like';
                     UPDATE taste_cards SET withdrawn_at = NULL",
                )
                .await;
        }
    }
}

#[tokio::test]
async fn a_pair_with_nineteen_shared_answers_left_is_not_introduced() {
    let world = World::start(2, 25).await;
    // Person 1 answers cards 1 to 22, person 2 answers 1 to 20 and 23 to 25; both like 1 to 3.
    world
        .sql(&between(
            "UPDATE taste_answers a SET answer = CASE
                 WHEN c.position <= 3 THEN 'like'
                 WHEN a.membership_id = $me AND c.position > 22 THEN 'skip'
                 WHEN a.membership_id = $other AND c.position IN (21, 22) THEN 'skip'
                 ELSE 'pass' END
             FROM taste_cards c WHERE c.id = a.card_id",
            1,
            2,
        ))
        .await;
    let (reservation, round) = world.reserve(1, false, 42).await;
    assert_eq!(round.pairs.len(), 1);
    world
        .sql(&between(
            "UPDATE taste_answers SET answer = 'skip' WHERE membership_id = $me
             AND card_id = (SELECT id FROM taste_cards WHERE position = 20)",
            1,
            2,
        ))
        .await;
    assert_eq!(world.repo.save(reservation, round).await.unwrap().pairs, 0);
    assert_eq!(world.count("taste_introductions").await, 0);
    assert_eq!(world.waits().await, [1, 1]);
}

#[tokio::test]
async fn a_save_makes_a_later_stop_wait_and_ignores_user_locks() {
    let world = World::start(2, 20).await;
    let (reservation, round) = world.reserve(1, false, 22).await;
    let mut user_lock = world.pool.begin().await.unwrap();
    sqlx::query("SELECT id FROM users WHERE id = $1 FOR NO KEY UPDATE")
        .bind(person(1))
        .execute(&mut *user_lock)
        .await
        .unwrap();
    let mut blocker = world.pool.begin().await.unwrap();
    sqlx::query("SELECT number FROM taste_rounds FOR UPDATE")
        .execute(&mut *blocker)
        .await
        .unwrap();
    let repo = world.repo.clone();
    let saving = tokio::spawn(async move { repo.save(reservation, round).await });
    world.until_barrier("ExclusiveLock", true).await;
    let pool = world.pool.clone();
    let stopping = tokio::spawn(async move {
        let mut tx = pool.begin().await.unwrap();
        PgConversationRepository.lock_shared(&mut tx).await.unwrap();
        let stop = ContactStop {
            from_user: UserId(person(1)),
            to_user: UserId(person(2)),
            reason: ContactStopReason::Block,
            frozen_delivered_sequence: None,
            frozen_read_sequence: None,
        };
        PgConversationRepository
            .insert_stop(&mut tx, stop)
            .await
            .unwrap();
        tx.commit().await.unwrap();
    });
    world.until_barrier("ShareLock", false).await;
    blocker.commit().await.unwrap();
    let limit = Duration::from_secs(5);
    let summary = tokio::time::timeout(limit, saving).await.unwrap().unwrap();
    assert_eq!(summary.unwrap().pairs, 1);
    user_lock.rollback().await.unwrap();
    tokio::time::timeout(limit, stopping)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        world
            .count("taste_introduction_sides WHERE round_number = 1")
            .await,
        2
    );
    assert_eq!(world.count("taste_introduction_likes").await, 3);
    assert_eq!(world.count("taste_rounds r JOIN taste_introductions i ON i.round_number = r.number WHERE i.created_at = r.completed_at AND i.closes_at = r.closes_at AND i.closes_at = i.created_at + interval '144 hours'").await, 1);
    assert_eq!(world.count("taste_round_snapshot").await, 0);
    // Both have an open introduction now.
    assert!(matches!(world.refused(2, false).await, RoundError::Size));
}

#[tokio::test]
async fn people_who_may_not_meet_are_never_paired() {
    let world = World::start(2, 20).await;
    assert_eq!(world.possible_pairs().await, 1);
    let chat = format!(
        "INSERT INTO conversations (id, kind, direct_key) VALUES (gen_random_uuid(), 'direct', '{}:{}')",
        person(1),
        person(2)
    );
    for obstacle in [
        "INSERT INTO taste_introductions (id, user_a, user_b, membership_a, membership_b, created_at, closes_at)
         SELECT gen_random_uuid(), $me, $other, $me, $other, at, at + interval '144 hours' FROM (SELECT now() - interval '145 hours' AS at) t",
        chat.as_str(),
        "INSERT INTO contact_stops (from_user, to_user, reason) VALUES ($other, $me, 'ended')",
        "UPDATE taste_memberships SET city = 'different' WHERE id = $me",
        "UPDATE taste_memberships SET language = 'fr' WHERE id = $me",
        "UPDATE taste_memberships SET intent = CASE id WHEN $me THEN 'friendship' ELSE 'casual_talk' END",
    ] {
        world.sql(&between(obstacle, 1, 2)).await;
        assert_eq!(world.possible_pairs().await, 0, "{obstacle}");
        world
            .sql(
                "DELETE FROM taste_introductions; DELETE FROM conversations; DELETE FROM contact_stops;
                 UPDATE taste_memberships SET city = 'City', language = 'en', intent = 'open'",
            )
            .await;
        assert_eq!(world.possible_pairs().await, 1, "{obstacle}");
    }
}

#[tokio::test]
async fn people_who_are_not_eligible_are_not_reserved() {
    let world = World::start(2, 20).await;
    for change in [
        "UPDATE taste_memberships SET paused = true WHERE id = $me",
        "UPDATE taste_memberships SET introductions_enabled = false WHERE id = $me",
        "UPDATE taste_memberships SET left_at = now() WHERE id = $me",
        "UPDATE taste_adult_answers SET answer = 'refused' WHERE user_id = $me",
        "UPDATE users SET email_verified_at = NULL WHERE id = $me",
        "UPDATE users SET deleted_at = now(), email = NULL, password_hash = NULL WHERE id = $me",
        "UPDATE taste_answers SET answer = 'skip' WHERE membership_id = $me AND card_id = (SELECT id FROM taste_cards WHERE position = 1)",
        "UPDATE taste_cards SET withdrawn_at = now() WHERE position = 1",
    ] {
        world.sql(&between(change, 1, 2)).await;
        assert!(
            matches!(world.refused(1, false).await, RoundError::Size),
            "{change}"
        );
        world
            .sql(&between(
                "UPDATE taste_memberships SET paused = false, introductions_enabled = true, left_at = NULL;
                 UPDATE taste_adult_answers SET answer = 'confirmed';
                 UPDATE users SET deleted_at = NULL, email = 'person1@example.test', password_hash = 'hash', email_verified_at = now() WHERE id = $me;
                 UPDATE taste_answers SET answer = 'like';
                 UPDATE taste_cards SET withdrawn_at = NULL",
                1,
                2,
            ))
            .await;
        assert_eq!(world.possible_pairs().await, 1, "{change}");
    }
}

#[tokio::test]
async fn only_one_of_two_simultaneous_reservations_wins() {
    let world = World::start(2, 20).await;
    let (one, two) = tokio::join!(
        world.repo.reserve(1, false, Ok(1), Uuid::now_v7()),
        world.repo.reserve(1, false, Ok(2), Uuid::now_v7())
    );
    assert!(matches!(
        (one, two),
        (Ok(ReserveResult::Reserved(_)), Err(RoundError::Busy))
            | (Err(RoundError::Busy), Ok(ReserveResult::Reserved(_)))
    ));
}

#[tokio::test]
async fn a_round_that_cannot_be_computed_leaves_nothing_reserved() {
    let world = World::start(2, 21).await;
    let service = world.service(2);
    // A round taken over with a snapshot that the engine refuses.
    let _crashed = world.reserve(1, false, 42).await;
    world.sql(&between("UPDATE taste_round_snapshot SET snapshot = jsonb_set(snapshot, '{2,answers}', '[]') WHERE membership_id = $me", 1, 2)).await;
    world.lease_expires().await;
    assert!(matches!(
        service.run(1, false).await,
        Err(RoundError::Compute)
    ));
    assert_eq!(world.count("taste_rounds").await, 0);
    // A fresh round in which a wait grows beyond what can be stored.
    world.sql(&between("UPDATE taste_memberships SET city = 'different' WHERE id = $me; INSERT INTO taste_waits VALUES ($me, 9223372036854775807)", 1, 2)).await;
    assert!(matches!(
        service.run(1, false).await,
        Err(RoundError::Compute)
    ));
    assert_eq!(world.count("taste_rounds").await, 0);
    assert_eq!(world.waits().await, [i64::MAX]);
    world
        .sql("UPDATE taste_memberships SET city = 'City'")
        .await;
    assert_eq!(service.run(1, false).await.unwrap().pairs, 1);
}

#[tokio::test]
async fn repeating_a_completed_round_reports_nothing_and_changes_no_row() {
    let world = World::start(2, 20).await;
    let service = world.service(2);
    let rows = async || -> String {
        sqlx::query_scalar(
            "SELECT jsonb_build_array(
                 (SELECT jsonb_agg(jsonb_build_array(t.xmin::text, to_jsonb(t))) FROM taste_rounds t),
                 (SELECT jsonb_agg(jsonb_build_array(t.xmin::text, to_jsonb(t))) FROM taste_introductions t),
                 (SELECT jsonb_agg(jsonb_build_array(t.xmin::text, to_jsonb(t))) FROM taste_introduction_sides t),
                 (SELECT jsonb_agg(jsonb_build_array(t.xmin::text, to_jsonb(t))) FROM taste_waits t),
                 (SELECT count(*) FROM taste_round_snapshot))::text",
        )
        .fetch_one(&world.pool)
        .await
        .unwrap()
    };
    let first = service.run(1, false).await.unwrap();
    assert_eq!((first.people, first.pairs, first.completed), (2, 1, false));
    let before = rows().await;
    let again = service.run(1, false).await.unwrap();
    assert_eq!((again.people, again.pairs, again.completed), (0, 0, true));
    assert_eq!(rows().await, before);
}

#[tokio::test]
async fn a_trial_round_is_stored_with_its_groups_and_scores() {
    let world = World::start(4, 21).await;
    let (reservation, expected) = world.reserve(1, true, 42).await;
    let random = expected.pairs.iter().find(|p| p.group == Group::Random);
    let random_score = random.unwrap().score;
    assert_ne!(random_score, 0);
    world
        .repo
        .discard(reservation.number, reservation.owner, reservation.fence)
        .await
        .unwrap();
    let summary = world.service(4).run(1, true).await.unwrap();
    assert_eq!((summary.people, summary.pairs), (4, 2));
    assert_eq!(
        world
            .count("taste_rounds WHERE trial AND state = 'completed'")
            .await,
        1
    );
    let scores: Vec<(String, i64)> = sqlx::query_as(
        "SELECT trial_group, score FROM taste_introduction_scores ORDER BY trial_group",
    )
    .fetch_all(&world.pool)
    .await
    .unwrap();
    assert_eq!(scores.len(), 2);
    assert_eq!(scores[0], ("random".to_string(), random_score));
    assert_eq!(scores[1].0, "taste");
}

/// Runs `relay-server matching-round`, which goes through `bootstrap::dispatch`.
#[cfg(unix)]
async fn command(args: &[&str], env: &[(&str, &std::ffi::OsStr)]) -> std::process::Output {
    use std::process::{Command, Stdio};
    let mut child = Command::new(env!("CARGO_BIN_EXE_relay-server"))
        .arg("matching-round")
        .args(args)
        .env_remove("RELAY_DATABASE_URL")
        .env_remove("RELAY_MATCHING_TESTERS")
        .env("RELAY_MATCHING", "true")
        .env("RELAY_CONTACT_STOPS", "true")
        .env(
            "RELAY_MATCHING_OWN_ACCOUNTS",
            format!("{},{}", person(1), person(2)),
        )
        .envs(env.iter().copied())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let status = tokio::time::timeout(Duration::from_secs(30), async {
        while child.try_wait().unwrap().is_none() {
            tokio::task::yield_now().await;
        }
    })
    .await;
    if status.is_err() {
        child.kill().unwrap();
    }
    let output = child.wait_with_output().unwrap();
    status.unwrap();
    output
}

#[cfg(unix)]
#[tokio::test]
async fn the_command_refuses_bad_arguments_and_names_each_unreadable_setting() {
    use std::{ffi::OsStr, os::unix::ffi::OsStrExt};
    let error = relay_server::bootstrap::dispatch(&["matching-round", "1", "--wrong"])
        .await
        .unwrap_err();
    assert!(error.to_string().contains("usage: matching-round"));
    for args in [&["bad"][..], &["1", "--wrong"][..]] {
        let output = command(args, &[]).await;
        assert!(!output.status.success());
        assert!(String::from_utf8_lossy(&output.stderr).contains("usage: matching-round"));
    }
    for setting in [
        "RELAY_MATCHING",
        "RELAY_MATCHING_OWN_ACCOUNTS",
        "RELAY_MATCHING_TESTERS",
    ] {
        let output = command(&["1"], &[(setting, OsStr::from_bytes(&[0xff]))]).await;
        assert!(!output.status.success(), "{setting}");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(stderr.contains(setting), "{setting}: {stderr}");
    }
}

#[cfg(unix)]
#[tokio::test]
async fn the_command_runs_a_trial_round_once() {
    let world = World::start(2, 20).await;
    let env = [("RELAY_DATABASE_URL", std::ffi::OsStr::new(&world.url))];
    for expected in ["People: 2, pairs: 1\n", "Round already completed\n"] {
        let output = command(&["1", "--trial"], &env).await;
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert_eq!(String::from_utf8_lossy(&output.stdout), expected);
        assert_eq!(
            world
                .count("taste_rounds WHERE number = 1 AND trial AND state = 'completed'")
                .await,
            1
        );
    }
}

#[tokio::test]
async fn chat_reports_in_either_direction_are_excluded_by_the_existing_chat() {
    let world = World::start(2, 20).await;
    world
        .sql(&format!(
            "INSERT INTO conversations (id, kind, direct_key) VALUES ('{}', 'direct', '{}:{}')",
            person(10),
            person(1),
            person(2)
        ))
        .await;
    for (reporter, reported) in [(1, 2), (2, 1)] {
        world.sql(&between(&format!("INSERT INTO chat_reports (id, reporter, reported, conversation_id, reason) VALUES (gen_random_uuid(), $me, $other, '{}', 'spam')", person(10)), reporter, reported)).await;
        assert_eq!(world.possible_pairs().await, 0);
        world.sql("DELETE FROM chat_reports").await;
    }
}
