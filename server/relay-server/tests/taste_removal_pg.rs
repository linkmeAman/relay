#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use common::races::deadlock_count;
use relay_domain::{Clock, DeviceId, Timestamp, UserId};
use relay_server::{
    config::DatabaseConfig,
    infrastructure::postgres::{
        self, PgUnitOfWork, conversations::PgConversationRepository, outbox::PgOutboxWriter,
        sync::PgSyncRepository, taste::PgTasteRepository, users::PgUserRepository,
    },
    modules::{
        conversations::ContactStopsService,
        sync::SyncService,
        taste::{ReportAdmin, TastePruner, TasteRemoval},
        uow::{EligibilityBarrier, UnitOfWork},
        users::UserService,
    },
    taste_engine::{Answer as EngineAnswer, Snapshot, round},
};
use sqlx::PgPool;
use std::{
    sync::{
        Arc,
        atomic::{AtomicI64, Ordering},
    },
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use testcontainers_modules::{
    postgres::Postgres,
    testcontainers::{ContainerAsync, ImageExt, runners::AsyncRunner},
};
use uuid::Uuid;

#[derive(Clone)]
struct TestClock(Arc<AtomicI64>);

impl TestClock {
    fn now_utc() -> Self {
        let secs = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_secs();
        Self(Arc::new(AtomicI64::new(i64::try_from(secs).unwrap())))
    }

    fn advance_hours(&self, hours: i64) {
        self.0.fetch_add(hours * 3600, Ordering::SeqCst);
    }
}

impl Clock for TestClock {
    fn now(&self) -> Timestamp {
        let secs = u64::try_from(self.0.load(Ordering::SeqCst)).unwrap();
        Timestamp(UNIX_EPOCH + Duration::from_secs(secs))
    }
}

async fn setup_db() -> (ContainerAsync<Postgres>, PgPool) {
    let container = Postgres::default()
        .with_tag("17-alpine")
        .start()
        .await
        .unwrap();
    let url = format!(
        "postgres://postgres:postgres@{}:{}/postgres",
        container.get_host().await.unwrap(),
        container.get_host_port_ipv4(5432).await.unwrap()
    );
    let config =
        DatabaseConfig::from_env(|key| (key == "RELAY_DATABASE_URL").then(|| url.clone())).unwrap();
    let pool = postgres::connect_pool(&config).await.unwrap();
    postgres::run_migrations(&pool).await.unwrap();
    (container, pool)
}

async fn insert_user(pool: &PgPool, handle: &str) -> UserId {
    let id = UserId(Uuid::now_v7());
    sqlx::query!(
        "INSERT INTO users (id, handle, email, password_hash, email_verified_at)
         VALUES ($1, $2, $3, 'hash', now()) /* taste removal fixture */",
        id.0,
        handle,
        format!("{handle}@example.test"),
    )
    .execute(pool)
    .await
    .unwrap();
    id
}

async fn insert_device(pool: &PgPool, user: UserId) -> DeviceId {
    let id = DeviceId(Uuid::now_v7());
    sqlx::query!(
        "INSERT INTO devices (id, user_id, platform) VALUES ($1, $2, 'ios') /* taste removal fixture */",
        id.0,
        user.0,
    )
    .execute(pool)
    .await
    .unwrap();
    id
}

fn removal_service(
    pool: &PgPool,
    clock: TestClock,
) -> TasteRemoval<
    PgUnitOfWork,
    PgTasteRepository,
    PgConversationRepository,
    PgUserRepository,
    TestClock,
> {
    TasteRemoval::new(
        PgUnitOfWork::new(pool.clone()),
        PgTasteRepository,
        PgConversationRepository,
        PgUserRepository::new(pool.clone()),
        clock,
    )
}

fn stops_service(
    pool: &PgPool,
) -> ContactStopsService<
    PgUnitOfWork,
    PgConversationRepository,
    PgUserRepository,
    PgSyncRepository,
    PgOutboxWriter,
> {
    let uow = PgUnitOfWork::new(pool.clone());
    ContactStopsService::new(
        uow.clone(),
        PgConversationRepository,
        UserService::new(PgUserRepository::new(pool.clone())),
        SyncService::new(uow, PgSyncRepository),
        PgOutboxWriter,
    )
}

fn ordered_pair(a: UserId, b: UserId) -> (UserId, UserId) {
    if a.0 < b.0 { (a, b) } else { (b, a) }
}

#[tokio::test]
async fn remove_all_and_remove_stops_of_clear_filled_user_preserve_peer_and_repeat() {
    let (_container, pool) = setup_db().await;
    let alice = insert_user(&pool, "alice_full").await;
    let bob = insert_user(&pool, "bob_full").await;
    let carol = insert_user(&pool, "carol_full").await;
    let alice_dev = insert_device(&pool, alice).await;
    let bob_dev = insert_device(&pool, bob).await;

    let card1 = Uuid::now_v7();
    let card2 = Uuid::now_v7();
    sqlx::query!(
        "INSERT INTO taste_cards (id, position, language, description, picture_hash, rights_record)
         VALUES ($1, 1, 'en', 'meme one', '\\x0102', 'rights 1'),
                ($2, 2, 'en', 'meme two', '\\x0304', 'rights 2') /* removal cards */",
        card1,
        card2,
    )
    .execute(&pool)
    .await
    .unwrap();

    // Ordinary chats + matches.
    let (ab_a, ab_b) = ordered_pair(alice, bob);
    let (bc_a, bc_b) = ordered_pair(bob, carol);
    let chat_ab = Uuid::now_v7();
    let chat_bc = Uuid::now_v7();
    for (chat, key, u1, u2) in [
        (chat_ab, format!("{}:{}", ab_a.0, ab_b.0), ab_a, ab_b),
        (chat_bc, format!("{}:{}", bc_a.0, bc_b.0), bc_a, bc_b),
    ] {
        sqlx::query!(
            "INSERT INTO conversations (id, kind, direct_key) VALUES ($1, 'direct', $2) /* removal chat */",
            chat,
            key,
        )
        .execute(&pool)
        .await
        .unwrap();
        sqlx::query!(
            "INSERT INTO conversation_counters (conversation_id, last_sequence) VALUES ($1, 1) /* removal counter */",
            chat,
        )
        .execute(&pool)
        .await
        .unwrap();
        sqlx::query!(
            "INSERT INTO conversation_members (conversation_id, user_id) VALUES ($1, $2), ($1, $3) /* removal members */",
            chat,
            u1.0,
            u2.0,
        )
        .execute(&pool)
        .await
        .unwrap();
    }
    sqlx::query!(
        "INSERT INTO messages (id, conversation_id, sender_id, sender_device_id, client_message_id, sequence_number, content_type, body)
         VALUES ($1, $2, $3, $4, $5, 1, 'text/plain', '\\x6869') /* removal msg */",
        Uuid::now_v7(),
        chat_ab,
        alice.0,
        alice_dev.0,
        Uuid::now_v7(),
    )
    .execute(&pool)
    .await
    .unwrap();

    // Contact stops involving Alice (by and against) plus an unrelated stop (bob -> carol).
    sqlx::query!(
        "INSERT INTO contact_stops (from_user, to_user, reason)
         VALUES ($1, $2, 'block'),
                ($2, $1, 'ended'),
                ($3, $1, 'block'),
                ($2, $3, 'block') /* removal stops */",
        alice.0,
        bob.0,
        carol.0,
    )
    .execute(&pool)
    .await
    .unwrap();

    let uow = PgUnitOfWork::new(pool.clone());
    let removal = removal_service(&pool, TestClock::now_utc());
    let stops = stops_service(&pool);

    async fn check_left_over(pool: &PgPool, user: UserId) -> i64 {
        let removal = removal_service(pool, TestClock::now_utc());
        let mut tx = pool.begin().await.unwrap();
        let count = removal.left_over(&mut tx, user).await.unwrap();
        tx.commit().await.unwrap();
        count
    }

    assert_eq!(check_left_over(&pool, alice).await, 0);

    // Populate every taste table incrementally and assert left_over sees each table.
    sqlx::query!(
        "INSERT INTO taste_adult_answers (user_id, answer, answered_at)
         VALUES ($1, 'confirmed', now()), ($2, 'confirmed', now()), ($3, 'confirmed', now()) /* removal adult */",
        alice.0,
        bob.0,
        carol.0,
    )
    .execute(&pool)
    .await
    .unwrap();
    assert_eq!(check_left_over(&pool, alice).await, 1);

    let alice_old_p = Uuid::now_v7();
    let alice_p = Uuid::now_v7();
    let bob_p = Uuid::now_v7();
    let carol_p = Uuid::now_v7();
    sqlx::query!(
        "INSERT INTO taste_memberships
            (id, user_id, nickname, city, language, intent, humour_tags, consent_version, consented_at, introductions_enabled, paused, generation, joined_at, left_at)
         VALUES ($1, $5, 'AliceOld', 'NYC', 'en', 'open', ARRAY['dry'], '1', now(), true, false, 0, now() - interval '10 days', now() - interval '5 days'),
                ($2, $5, 'Alice', 'NYC', 'en', 'open', ARRAY['dry'], '1', now(), true, false, 0, now(), NULL),
                ($3, $6, 'Bob', 'NYC', 'en', 'open', ARRAY['puns'], '1', now(), true, false, 0, now(), NULL),
                ($4, $7, 'Carol', 'NYC', 'en', 'open', ARRAY['dark'], '1', now(), true, false, 0, now(), NULL) /* removal memberships */",
        alice_old_p,
        alice_p,
        bob_p,
        carol_p,
        alice.0,
        bob.0,
        carol.0,
    )
    .execute(&pool)
    .await
    .unwrap();
    assert_eq!(check_left_over(&pool, alice).await, 3);

    sqlx::query!(
        "INSERT INTO taste_answers (membership_id, card_id, answer, tone, answered_at)
         VALUES ($1, $4, 'like', 'so_me', now()), ($2, $4, 'like', NULL, now()), ($3, $4, 'like', NULL, now()) /* removal answers */",
        alice_p,
        bob_p,
        carol_p,
        card1,
    )
    .execute(&pool)
    .await
    .unwrap();
    assert_eq!(check_left_over(&pool, alice).await, 4);

    sqlx::query!(
        "INSERT INTO taste_answer_revisions (membership_id, card_id, device_id, revision)
         VALUES ($1, $3, $4, 1), ($2, $3, $5, 1) /* removal revisions */",
        alice_p,
        bob_p,
        card1,
        alice_dev.0,
        bob_dev.0,
    )
    .execute(&pool)
    .await
    .unwrap();
    assert_eq!(check_left_over(&pool, alice).await, 5);

    // Completed round (for introductions) + reserved round (for snapshot).
    sqlx::query!(
        "INSERT INTO taste_rounds (number, seed, engine_version, trial, state, fence, created_at, completed_at, closes_at)
         VALUES (1, 123, '1', false, 'completed', 0, now() - interval '1 day', now() - interval '1 day', now() + interval '144 hours'),
                (2, 456, '1', false, 'reserved', 0, now(), NULL, now() + interval '144 hours') /* removal rounds */",
    )
    .execute(&pool)
    .await
    .unwrap();

    sqlx::query!(
        "INSERT INTO taste_round_snapshot (round_number, membership_id, generation, snapshot)
         VALUES (2, $1, 0, '{}'), (2, $2, 0, '{}') /* removal snapshots */",
        alice_p,
        bob_p,
    )
    .execute(&pool)
    .await
    .unwrap();
    assert_eq!(check_left_over(&pool, alice).await, 6);

    sqlx::query!(
        "INSERT INTO taste_waits (membership_id, rounds) VALUES ($1, 2), ($2, 1) /* removal waits */",
        alice_p,
        bob_p,
    )
    .execute(&pool)
    .await
    .unwrap();
    assert_eq!(check_left_over(&pool, alice).await, 7);

    let intro_ab = Uuid::now_v7();
    let intro_bc = Uuid::now_v7();
    let (ma_ab, mb_ab) = if ab_a == alice {
        (alice_p, bob_p)
    } else {
        (bob_p, alice_p)
    };
    let (ma_bc, mb_bc) = if bc_a == bob {
        (bob_p, carol_p)
    } else {
        (carol_p, bob_p)
    };
    sqlx::query!(
        "INSERT INTO taste_introductions (id, round_number, user_a, user_b, membership_a, membership_b, created_at, closes_at)
         VALUES ($1, 1, $2, $3, $4, $5, now(), now() + interval '144 hours'),
                ($6, 1, $7, $8, $9, $10, now(), now() + interval '144 hours') /* removal intros */",
        intro_ab,
        ab_a.0,
        ab_b.0,
        ma_ab,
        mb_ab,
        intro_bc,
        bc_a.0,
        bc_b.0,
        ma_bc,
        mb_bc,
    )
    .execute(&pool)
    .await
    .unwrap();
    assert_eq!(check_left_over(&pool, alice).await, 8);

    // Note: round 1 has both intros only if different users; use round 2 (completed or distinct round)
    // Wait: taste_introduction_sides has UNIQUE (round_number, user_id), so put intro_bc on round 3!
    // Let's test sides on round 1 for intro_ab, and round 3 for intro_bc!
    sqlx::query!(
        "INSERT INTO taste_rounds (number, seed, engine_version, trial, state, fence, created_at, completed_at, closes_at)
         VALUES (3, 789, '1', false, 'completed', 0, now() - interval '2 days', now() - interval '2 days', now() + interval '144 hours') /* removal round 3 */",
    )
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query!(
        "UPDATE taste_introductions SET round_number = 3 WHERE id = $1 /* move bc to round 3 */",
        intro_bc,
    )
    .execute(&pool)
    .await
    .unwrap();

    sqlx::query!(
        "INSERT INTO taste_introduction_sides (introduction_id, round_number, membership_id, user_id, other_user_id, other_nickname, reply)
         VALUES ($1, 1, $2, $3, $4, 'Bob', 'interested'),
                ($1, 1, $5, $4, $3, 'Alice', NULL),
                ($6, 3, $5, $4, $7, 'Carol', NULL),
                ($6, 3, $8, $7, $4, 'Bob', NULL) /* removal sides */",
        intro_ab,
        alice_p,
        alice.0,
        bob.0,
        bob_p,
        intro_bc,
        carol.0,
        carol_p,
    )
    .execute(&pool)
    .await
    .unwrap();
    assert_eq!(check_left_over(&pool, alice).await, 10);

    sqlx::query!(
        "INSERT INTO taste_introduction_scores (introduction_id, membership_a, membership_b, trial_group, score)
         VALUES ($1, $2, $3, 'taste', 100), ($4, $5, $6, 'taste', 200) /* removal scores */",
        intro_ab,
        ma_ab,
        mb_ab,
        intro_bc,
        ma_bc,
        mb_bc,
    )
    .execute(&pool)
    .await
    .unwrap();
    assert_eq!(check_left_over(&pool, alice).await, 11);

    sqlx::query!(
        "INSERT INTO taste_introduction_likes (introduction_id, position, card_id)
         VALUES ($1, 1, $2), ($3, 1, $2) /* removal likes */",
        intro_ab,
        card1,
        intro_bc,
    )
    .execute(&pool)
    .await
    .unwrap();
    assert_eq!(check_left_over(&pool, alice).await, 12);

    sqlx::query!(
        "INSERT INTO taste_matches (user_a, user_b, conversation_id, created_at)
         VALUES ($1, $2, $3, now()), ($4, $5, $6, now()) /* removal matches */",
        ab_a.0,
        ab_b.0,
        chat_ab,
        bc_a.0,
        bc_b.0,
        chat_bc,
    )
    .execute(&pool)
    .await
    .unwrap();
    assert_eq!(check_left_over(&pool, alice).await, 13);

    // Run account-deletion removal inside a transaction holding barrier(shared) + users(alice) FOR NO KEY UPDATE.
    let mut tx = uow.begin().await.unwrap();
    PgConversationRepository.lock_shared(&mut tx).await.unwrap();
    sqlx::query!(
        "SELECT id FROM users WHERE id = $1 FOR NO KEY UPDATE /* removal lock user */",
        alice.0,
    )
    .fetch_one(&mut *tx)
    .await
    .unwrap();
    assert_eq!(stops.stops_left(&mut tx, alice).await.unwrap(), 3);
    assert_eq!(stops.remove_stops_of(&mut tx, alice).await.unwrap(), 3);
    assert_eq!(stops.stops_left(&mut tx, alice).await.unwrap(), 0);
    removal.remove_all(&mut tx, alice).await.unwrap();
    assert_eq!(removal.left_over(&mut tx, alice).await.unwrap(), 0);
    uow.commit(tx).await.unwrap();

    // Repeat both operations ("twice") — idempotent with 0 remaining.
    let mut tx = uow.begin().await.unwrap();
    PgConversationRepository.lock_shared(&mut tx).await.unwrap();
    sqlx::query!(
        "SELECT id FROM users WHERE id = $1 FOR NO KEY UPDATE /* removal lock user twice */",
        alice.0,
    )
    .fetch_one(&mut *tx)
    .await
    .unwrap();
    assert_eq!(stops.remove_stops_of(&mut tx, alice).await.unwrap(), 0);
    assert_eq!(stops.stops_left(&mut tx, alice).await.unwrap(), 0);
    removal.remove_all(&mut tx, alice).await.unwrap();
    assert_eq!(removal.left_over(&mut tx, alice).await.unwrap(), 0);
    uow.commit(tx).await.unwrap();

    // Verify shared rows with Bob are gone, while Bob's own data + (bob, carol) data stay untouched.
    let shared_sides: i64 = sqlx::query_scalar!(
        "SELECT count(*) AS \"count!\" FROM taste_introduction_sides WHERE introduction_id = $1 /* shared sides gone */",
        intro_ab,
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(shared_sides, 0);
    assert_eq!(check_left_over(&pool, bob).await, 12);

    // Unrelated stop (bob -> carol) stays, and zero contact.changed events were created.
    let remaining_stops: i64 = sqlx::query_scalar!(
        "SELECT count(*) AS \"count!\" FROM contact_stops /* unrelated stop stays */"
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(remaining_stops, 1);
    let stop_events: i64 = sqlx::query_scalar!(
        "SELECT count(*) AS \"count!\" FROM user_events WHERE event_type = 'contact.changed' /* removal no events */"
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(stop_events, 0);

    // Ordinary chat, cards, and rounds stay.
    let msg_count: i64 = sqlx::query_scalar!(
        "SELECT count(*) AS \"count!\" FROM messages WHERE conversation_id = $1 /* removal msg stays */",
        chat_ab,
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(msg_count, 1);
    let card_count: i64 =
        sqlx::query_scalar!("SELECT count(*) AS \"count!\" FROM taste_cards /* cards stay */")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(card_count, 2);

    // A reserved round whose snapshot lost Alice can still invalidate the dropped pair and complete.
    let row_answers = vec![EngineAnswer::Like; 20];
    let snapshot = Snapshot::new(vec![row_answers.clone(), row_answers]).unwrap();
    let mut r = round::run(&snapshot, &[0, 1], 7, false, |u, v| u != v).unwrap();
    assert_eq!(r.pairs.len(), 1);
    // Suppose index 0 (Alice) is gone while index 1 (Bob) survives: invalidate drops the pair.
    round::invalidate(&mut r, |a, b| a != 0 && b != 0).unwrap();
    assert!(r.pairs.is_empty());
    assert_eq!(r.wait[1], 2);
    let mut tx = uow.begin().await.unwrap();
    PgConversationRepository
        .lock_exclusive(&mut tx)
        .await
        .unwrap();
    sqlx::query!(
        "UPDATE taste_waits SET rounds = $2 WHERE membership_id = $1 /* surviving wait */",
        bob_p,
        i64::try_from(r.wait[1]).unwrap(),
    )
    .execute(&mut *tx)
    .await
    .unwrap();
    sqlx::query!(
        "UPDATE taste_rounds SET state = 'completed', completed_at = now() WHERE number = 2 /* finish reserved */"
    )
    .execute(&mut *tx)
    .await
    .unwrap();
    uow.commit(tx).await.unwrap();
}

#[tokio::test]
async fn clean_up_handles_open_and_closed_introductions_matches_and_refusals() {
    let (_container, pool) = setup_db().await;
    let alice = insert_user(&pool, "alice_clean").await;
    let bob = insert_user(&pool, "bob_clean").await;
    let carol = insert_user(&pool, "carol_clean").await;
    let dave = insert_user(&pool, "dave_clean").await;
    let refused_user = insert_user(&pool, "refused_clean").await;
    let alice_dev = insert_device(&pool, alice).await;

    let card = Uuid::now_v7();
    sqlx::query!(
        "INSERT INTO taste_cards (id, position, language, description, picture_hash, rights_record)
         VALUES ($1, 1, 'en', 'meme', '\\x01', 'rights') /* cleanup card */",
        card,
    )
    .execute(&pool)
    .await
    .unwrap();

    sqlx::query!(
        "INSERT INTO taste_adult_answers (user_id, answer, answered_at)
         VALUES ($1, 'confirmed', now()),
                ($2, 'confirmed', now()),
                ($3, 'confirmed', now()),
                ($4, 'confirmed', now()),
                ($5, 'refused', now()) /* cleanup adult */",
        alice.0,
        bob.0,
        carol.0,
        dave.0,
        refused_user.0,
    )
    .execute(&pool)
    .await
    .unwrap();

    let alice_p = Uuid::now_v7();
    let bob_p = Uuid::now_v7();
    let carol_p = Uuid::now_v7();
    let dave_p = Uuid::now_v7();
    let refused_p = Uuid::now_v7();
    sqlx::query!(
        "INSERT INTO taste_memberships
            (id, user_id, nickname, city, language, intent, humour_tags, consent_version, consented_at, introductions_enabled, paused, generation, joined_at, left_at)
         VALUES ($1, $6, 'AliceSecret', 'Berlin', 'en', 'open', ARRAY['dry'], '1', now() - interval '2 days', true, false, 1, now() - interval '2 days', now() - interval '1 hour'),
                ($2, $7, 'BobOpen', 'Berlin', 'en', 'open', ARRAY['puns'], '1', now() - interval '2 days', true, false, 0, now() - interval '2 days', NULL),
                ($3, $8, 'CarolOpen', 'Berlin', 'en', 'open', ARRAY['dry'], '1', now() - interval '10 days', true, false, 0, now() - interval '10 days', NULL),
                ($4, $9, 'DaveOpen', 'Berlin', 'en', 'open', ARRAY['dry'], '1', now() - interval '10 days', true, false, 0, now() - interval '10 days', NULL),
                ($5, $10, 'RefusedSecret', 'Berlin', 'en', 'open', ARRAY[]::text[], '1', now() - interval '2 days', false, false, 1, now() - interval '2 days', now() - interval '2 hours') /* cleanup memberships */",
        alice_p,
        bob_p,
        carol_p,
        dave_p,
        refused_p,
        alice.0,
        bob.0,
        carol.0,
        dave.0,
        refused_user.0,
    )
    .execute(&pool)
    .await
    .unwrap();

    sqlx::query!(
        "INSERT INTO taste_answers (membership_id, card_id, answer, tone, answered_at)
         VALUES ($1, $2, 'like', 'so_me', now()) /* cleanup answer */",
        alice_p,
        card,
    )
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query!(
        "INSERT INTO taste_answer_revisions (membership_id, card_id, device_id, revision)
         VALUES ($1, $2, $3, 1) /* cleanup rev */",
        alice_p,
        card,
        alice_dev.0,
    )
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query!(
        "INSERT INTO taste_rounds (number, seed, engine_version, trial, state, fence, created_at, completed_at, closes_at)
         VALUES (1, 11, '1', false, 'completed', 0, now() - interval '1 hour', now() - interval '1 hour', now() + interval '144 hours'),
                (2, 22, '1', false, 'completed', 0, now() - interval '150 hours', now() - interval '150 hours', now() - interval '6 hours') /* cleanup rounds */",
    )
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query!(
        "INSERT INTO taste_round_snapshot (round_number, membership_id, generation, snapshot)
         VALUES (1, $1, 0, '{}') /* cleanup snapshot */",
        alice_p,
    )
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query!(
        "INSERT INTO taste_waits (membership_id, rounds) VALUES ($1, 3) /* cleanup waits */",
        alice_p,
    )
    .execute(&pool)
    .await
    .unwrap();

    // Open introduction between Alice (left) and Bob (open).
    let (ab_a, ab_b) = ordered_pair(alice, bob);
    let (ma_ab, mb_ab) = if ab_a == alice {
        (alice_p, bob_p)
    } else {
        (bob_p, alice_p)
    };
    let intro_open = Uuid::now_v7();
    sqlx::query!(
        "INSERT INTO taste_introductions (id, round_number, user_a, user_b, membership_a, membership_b, created_at, closes_at)
         VALUES ($1, 1, $2, $3, $4, $5, now(), now() + interval '144 hours') /* cleanup open intro */",
        intro_open,
        ab_a.0,
        ab_b.0,
        ma_ab,
        mb_ab,
    )
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query!(
        "INSERT INTO taste_introduction_sides (introduction_id, round_number, membership_id, user_id, other_user_id, other_nickname, reply)
         VALUES ($1, 1, $2, $3, $4, 'BobOpen', NULL),
                ($1, 1, $5, $4, $3, 'AliceSecret', 'interested') /* cleanup open sides */",
        intro_open,
        alice_p,
        alice.0,
        bob.0,
        bob_p,
    )
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query!(
        "INSERT INTO taste_introduction_scores (introduction_id, membership_a, membership_b, trial_group, score)
         VALUES ($1, $2, $3, 'taste', 55) /* cleanup open score */",
        intro_open,
        ma_ab,
        mb_ab,
    )
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query!(
        "INSERT INTO taste_introduction_likes (introduction_id, position, card_id)
         VALUES ($1, 1, $2) /* cleanup open likes */",
        intro_open,
        card,
    )
    .execute(&pool)
    .await
    .unwrap();

    // Expired unmatched introduction where BOTH Carol and Dave are still open.
    let (cd_a, cd_b) = ordered_pair(carol, dave);
    let (ma_cd, mb_cd) = if cd_a == carol {
        (carol_p, dave_p)
    } else {
        (dave_p, carol_p)
    };
    let intro_pair_history = Uuid::now_v7();
    sqlx::query!(
        "INSERT INTO taste_introductions (id, round_number, user_a, user_b, membership_a, membership_b, created_at, closes_at)
         VALUES ($1, 2, $2, $3, $4, $5, now() - interval '150 hours', now() - interval '6 hours') /* cleanup expired open intro */",
        intro_pair_history,
        cd_a.0,
        cd_b.0,
        ma_cd,
        mb_cd,
    )
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query!(
        "INSERT INTO taste_introduction_sides (introduction_id, round_number, membership_id, user_id, other_user_id, other_nickname, reply)
         VALUES ($1, 2, $2, $3, $4, 'DaveOpen', 'not_now'),
                ($1, 2, $5, $4, $3, 'CarolOpen', NULL) /* cleanup expired sides */",
        intro_pair_history,
        carol_p,
        carol.0,
        dave.0,
        dave_p,
    )
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query!(
        "INSERT INTO taste_introduction_scores (introduction_id, membership_a, membership_b, trial_group, score)
         VALUES ($1, $2, $3, 'random', 0) /* cleanup expired score */",
        intro_pair_history,
        ma_cd,
        mb_cd,
    )
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query!(
        "INSERT INTO taste_introduction_likes (introduction_id, position, card_id)
         VALUES ($1, 1, $2) /* cleanup expired likes */",
        intro_pair_history,
        card,
    )
    .execute(&pool)
    .await
    .unwrap();

    let clock = TestClock::now_utc();
    let removal = removal_service(&pool, clock.clone());

    // Before intro_open closes:
    // - refused_user's period is removed, while adult answer 'refused' STAYS.
    // - alice's answers, revisions, snapshot, waits, own side, score and profile are gone;
    //   intro_open + Bob's side (with Alice's nickname) + shared likes + alice_p + confirmed adult STAY.
    // - intro_pair_history (both Carol and Dave open) keeps pair history, drops sides/scores/likes.
    assert_eq!(removal.clean_up(10).await.unwrap().removed, 1);
    assert_eq!(removal.clean_up(10).await.unwrap().removed, 0);

    let refused_answer: Option<String> = sqlx::query_scalar!(
        "SELECT answer FROM taste_adult_answers WHERE user_id = $1 /* refused stays */",
        refused_user.0,
    )
    .fetch_optional(&pool)
    .await
    .unwrap();
    assert_eq!(refused_answer.as_deref(), Some("refused"));

    let alice_profile = sqlx::query!(
        "SELECT nickname, city, language, intent, humour_tags FROM taste_memberships WHERE id = $1 /* scrubbed */",
        alice_p,
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(alice_profile.nickname, "");
    assert_eq!(alice_profile.city, "");
    assert_eq!(alice_profile.language, "");
    assert_eq!(alice_profile.intent, "");
    assert!(alice_profile.humour_tags.is_empty());

    let alice_rows: i64 = sqlx::query_scalar!(
        "SELECT (
            (SELECT count(*) FROM taste_answers WHERE membership_id = $1)
            + (SELECT count(*) FROM taste_answer_revisions WHERE membership_id = $1)
            + (SELECT count(*) FROM taste_round_snapshot WHERE membership_id = $1)
            + (SELECT count(*) FROM taste_waits WHERE membership_id = $1)
            + (SELECT count(*) FROM taste_introduction_sides WHERE membership_id = $1)
            + (SELECT count(*) FROM taste_introduction_scores WHERE introduction_id = $2)
         ) AS \"count!\" /* alice scrubbed rows */",
        alice_p,
        intro_open,
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(alice_rows, 0);

    let bob_side = sqlx::query!(
        "SELECT other_nickname, reply FROM taste_introduction_sides WHERE introduction_id = $1 AND membership_id = $2 /* bob side kept */",
        intro_open,
        bob_p,
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(bob_side.other_nickname, "AliceSecret");
    assert_eq!(bob_side.reply.as_deref(), Some("interested"));

    let likes_kept: i64 = sqlx::query_scalar!(
        "SELECT count(*) AS \"count!\" FROM taste_introduction_likes WHERE introduction_id = $1 /* open likes kept */",
        intro_open,
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(likes_kept, 1);

    let pair_history_kept: i64 = sqlx::query_scalar!(
        "SELECT count(*) AS \"count!\" FROM taste_introductions WHERE id = $1 /* pair history kept */",
        intro_pair_history,
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(pair_history_kept, 1);
    let pair_history_children: i64 = sqlx::query_scalar!(
        "SELECT (
            (SELECT count(*) FROM taste_introduction_sides WHERE introduction_id = $1)
            + (SELECT count(*) FROM taste_introduction_scores WHERE introduction_id = $1)
            + (SELECT count(*) FROM taste_introduction_likes WHERE introduction_id = $1)
         ) AS \"count!\" /* pair history stripped */",
        intro_pair_history,
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(pair_history_children, 0);

    // Advance virtual clock past intro_open.closes_at (144h) -> intro_open, alice_p, and confirmed adult are deleted.
    clock.advance_hours(145);
    assert_eq!(removal.clean_up(10).await.unwrap().removed, 1);
    assert_eq!(removal.clean_up(10).await.unwrap().removed, 0);

    let alice_after = sqlx::query_scalar!(
        "SELECT (
            (SELECT count(*) FROM taste_introductions WHERE id = $1)
            + (SELECT count(*) FROM taste_memberships WHERE id = $2)
            + (SELECT count(*) FROM taste_adult_answers WHERE user_id = $3)
         ) AS \"count!\" /* alice gone after close */",
        intro_open,
        alice_p,
        alice.0,
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(alice_after, 0);
}

#[tokio::test]
async fn clean_up_interrupted_between_periods_and_rejoin_keeps_new_period() {
    let (_container, pool) = setup_db().await;
    let alice = insert_user(&pool, "alice_rejoin").await;
    let bob = insert_user(&pool, "bob_second").await;

    let card = Uuid::now_v7();
    sqlx::query!(
        "INSERT INTO taste_cards (id, position, language, description, picture_hash, rights_record)
         VALUES ($1, 1, 'en', 'meme', '\\x01', 'rights') /* interrupt card */",
        card,
    )
    .execute(&pool)
    .await
    .unwrap();

    sqlx::query!(
        "INSERT INTO taste_adult_answers (user_id, answer, answered_at)
         VALUES ($1, 'confirmed', now()), ($2, 'confirmed', now()) /* interrupt adult */",
        alice.0,
        bob.0,
    )
    .execute(&pool)
    .await
    .unwrap();

    // Alice left oldest (P1), then rejoined (P_new). Bob left second (P2).
    let alice_old = Uuid::now_v7();
    let bob_old = Uuid::now_v7();
    let alice_new = Uuid::now_v7();
    sqlx::query!(
        "INSERT INTO taste_memberships
            (id, user_id, nickname, city, language, intent, humour_tags, consent_version, consented_at, introductions_enabled, paused, generation, joined_at, left_at)
         VALUES ($1, $4, 'AliceOld', 'NYC', 'en', 'open', ARRAY[]::text[], '1', now() - interval '3 days', true, false, 1, now() - interval '3 days', now() - interval '2 hours'),
                ($2, $5, 'BobOld', 'NYC', 'en', 'open', ARRAY[]::text[], '1', now() - interval '2 days', true, false, 1, now() - interval '2 days', now() - interval '1 hour'),
                ($3, $4, 'AliceNew', 'NYC', 'en', 'open', ARRAY['dry'], '1', now(), true, false, 0, now(), NULL) /* interrupt & rejoin */",
        alice_old,
        bob_old,
        alice_new,
        alice.0,
        bob.0,
    )
    .execute(&pool)
    .await
    .unwrap();

    sqlx::query!(
        "INSERT INTO taste_answers (membership_id, card_id, answer, tone, answered_at)
         VALUES ($1, $3, 'pass', NULL, now()), ($2, $3, 'like', 'so_me', now()) /* interrupt answers */",
        alice_old,
        alice_new,
        card,
    )
    .execute(&pool)
    .await
    .unwrap();

    let removal = removal_service(&pool, TestClock::now_utc());

    // Bounded clean_up(1) removes only the oldest period (alice_old), leaving bob_old and alice_new.
    assert_eq!(removal.clean_up(1).await.unwrap().removed, 1);
    assert_eq!(
        sqlx::query_scalar!(
            "SELECT count(*) AS \"count!\" FROM taste_memberships WHERE id = $1 /* alice_old gone */",
            alice_old,
        )
        .fetch_one(&pool)
        .await
        .unwrap(),
        0
    );
    assert_eq!(
        sqlx::query_scalar!(
            "SELECT count(*) AS \"count!\" FROM taste_memberships WHERE id = $1 /* bob_old still pending */",
            bob_old,
        )
        .fetch_one(&pool)
        .await
        .unwrap(),
        1
    );

    // Resuming clean_up removes bob_old and keeps alice_new + alice's confirmed adult answer.
    let pruner = TastePruner::new(
        removal_service(&pool, TestClock::now_utc()),
        ReportAdmin::new(PgUnitOfWork::new(pool.clone()), PgTasteRepository),
    );
    assert_eq!(pruner.clean_up_once().await.unwrap().removed, 1);
    assert_eq!(removal.clean_up(10).await.unwrap().removed, 0);

    let alice_new_exists: bool = sqlx::query_scalar!(
        "SELECT EXISTS (SELECT 1 FROM taste_memberships WHERE id = $1 AND left_at IS NULL) AS \"exists!\"",
        alice_new,
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert!(alice_new_exists);

    let alice_new_answers: i64 = sqlx::query_scalar!(
        "SELECT count(*) AS \"count!\" FROM taste_answers WHERE membership_id = $1 /* new period answers */",
        alice_new,
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(alice_new_answers, 1);

    let alice_confirmed: Option<String> = sqlx::query_scalar!(
        "SELECT answer FROM taste_adult_answers WHERE user_id = $1 /* confirmed kept with new period */",
        alice.0,
    )
    .fetch_optional(&pool)
    .await
    .unwrap();
    assert_eq!(alice_confirmed.as_deref(), Some("confirmed"));
}

#[tokio::test]
async fn concurrent_removals_and_exclusive_barrier_do_not_deadlock() {
    let (_container, pool) = setup_db().await;
    let alice = insert_user(&pool, "alice_race").await;
    let bob = insert_user(&pool, "bob_race").await;
    let (a, b) = ordered_pair(alice, bob);

    sqlx::query!(
        "INSERT INTO contact_stops (from_user, to_user, reason)
         VALUES ($1, $2, 'block'), ($2, $1, 'block'), ($1, $2, 'ended') /* race stops */",
        alice.0,
        bob.0,
    )
    .execute(&pool)
    .await
    .unwrap();

    sqlx::query!(
        "INSERT INTO taste_adult_answers (user_id, answer, answered_at)
         VALUES ($1, 'confirmed', now()), ($2, 'confirmed', now()) /* race adult */",
        alice.0,
        bob.0,
    )
    .execute(&pool)
    .await
    .unwrap();
    let p1 = Uuid::now_v7();
    let p2 = Uuid::now_v7();
    sqlx::query!(
        "INSERT INTO taste_memberships
            (id, user_id, nickname, city, language, intent, humour_tags, consent_version, consented_at, introductions_enabled, paused, generation, joined_at)
         VALUES ($1, $3, 'A', 'NYC', 'en', 'open', ARRAY[]::text[], '1', now(), true, false, 0, now()),
                ($2, $4, 'B', 'NYC', 'en', 'open', ARRAY[]::text[], '1', now(), true, false, 0, now()) /* race memberships */",
        p1,
        p2,
        alice.0,
        bob.0,
    )
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query!(
        "INSERT INTO taste_rounds (number, seed, engine_version, trial, state, fence, created_at, completed_at, closes_at)
         VALUES (1, 1, '1', false, 'completed', 0, now(), now(), now() + interval '144 hours') /* race round */",
    )
    .execute(&pool)
    .await
    .unwrap();
    let (ma, mb) = if a == alice { (p1, p2) } else { (p2, p1) };
    let intro = Uuid::now_v7();
    sqlx::query!(
        "INSERT INTO taste_introductions (id, round_number, user_a, user_b, membership_a, membership_b, created_at, closes_at)
         VALUES ($1, 1, $2, $3, $4, $5, now(), now() + interval '144 hours') /* race intro */",
        intro,
        a.0,
        b.0,
        ma,
        mb,
    )
    .execute(&pool)
    .await
    .unwrap();

    let deadlocks_before = deadlock_count(&pool).await;
    let start_barrier = Arc::new(tokio::sync::Barrier::new(2));
    let run_delete = |user: UserId| {
        let pool = pool.clone();
        let start_barrier = Arc::clone(&start_barrier);
        tokio::spawn(async move {
            let uow = PgUnitOfWork::new(pool.clone());
            let removal = removal_service(&pool, TestClock::now_utc());
            let stops = stops_service(&pool);
            let mut tx = uow.begin().await.unwrap();
            PgConversationRepository.lock_shared(&mut tx).await.unwrap();
            sqlx::query!(
                "SELECT id FROM users WHERE id = $1 FOR NO KEY UPDATE /* race user lock */",
                user.0,
            )
            .fetch_one(&mut *tx)
            .await
            .unwrap();
            start_barrier.wait().await;
            stops.remove_stops_of(&mut tx, user).await.unwrap();
            removal.remove_all(&mut tx, user).await.unwrap();
            assert_eq!(stops.stops_left(&mut tx, user).await.unwrap(), 0);
            assert_eq!(removal.left_over(&mut tx, user).await.unwrap(), 0);
            uow.commit(tx).await.unwrap();
        })
    };

    let (r1, r2) = tokio::time::timeout(Duration::from_secs(10), async {
        tokio::join!(run_delete(alice), run_delete(bob))
    })
    .await
    .unwrap();
    r1.unwrap();
    r2.unwrap();
    assert_eq!(deadlock_count(&pool).await, deadlocks_before);

    // clean_up respects the shared eligibility barrier against an exclusive round barrier.
    let carol = insert_user(&pool, "carol_barrier").await;
    sqlx::query!(
        "INSERT INTO taste_adult_answers (user_id, answer, answered_at) VALUES ($1, 'confirmed', now()) /* barrier adult */",
        carol.0,
    )
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query!(
        "INSERT INTO taste_memberships
            (id, user_id, nickname, city, language, intent, humour_tags, consent_version, consented_at, introductions_enabled, paused, generation, joined_at, left_at)
         VALUES ($1, $2, 'C', 'NYC', 'en', 'open', ARRAY[]::text[], '1', now() - interval '1 day', true, false, 1, now() - interval '1 day', now() - interval '1 hour') /* barrier period */",
        Uuid::now_v7(),
        carol.0,
    )
    .execute(&pool)
    .await
    .unwrap();

    let uow = PgUnitOfWork::new(pool.clone());
    let mut round = uow.begin().await.unwrap();
    PgConversationRepository
        .lock_exclusive(&mut round)
        .await
        .unwrap();
    let pool_clone = pool.clone();
    let cleanup_task = tokio::spawn(async move {
        removal_service(&pool_clone, TestClock::now_utc())
            .clean_up(10)
            .await
    });
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            let waiting: bool = sqlx::query_scalar!(
                "SELECT EXISTS (SELECT 1 FROM pg_lock_status() WHERE locktype = 'advisory' AND NOT granted) AS \"waiting!\" /* barrier wait */"
            )
            .fetch_one(&pool)
            .await
            .unwrap();
            if waiting {
                break;
            }
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
    uow.commit(round).await.unwrap();
    assert_eq!(
        tokio::time::timeout(Duration::from_secs(5), cleanup_task)
            .await
            .unwrap()
            .unwrap()
            .unwrap()
            .removed,
        1
    );
}
