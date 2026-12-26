#![allow(clippy::unwrap_used, clippy::expect_used)]

use relay_server::{config::DatabaseConfig, infrastructure::postgres};
use testcontainers_modules::{
    postgres::Postgres,
    testcontainers::{ImageExt, runners::AsyncRunner},
};

#[tokio::test]
async fn taste_schema_upgrade_constraints_and_membership_removal() {
    let container = Postgres::default()
        .with_tag("17-alpine")
        .start()
        .await
        .unwrap();
    let host = container.get_host().await.unwrap();
    let port = container.get_host_port_ipv4(5432).await.unwrap();
    let url = format!("postgres://postgres:postgres@{host}:{port}/postgres");
    let config =
        DatabaseConfig::from_env(|key| (key == "RELAY_DATABASE_URL").then(|| url.clone())).unwrap();
    let pool = postgres::connect_pool(&config).await.unwrap();
    let previous = sqlx::migrate::Migrator {
        migrations: postgres::MIGRATOR
            .migrations
            .iter()
            .filter(|m| m.version < 12)
            .cloned()
            .collect(),
        ..sqlx::migrate::Migrator::DEFAULT
    };
    previous.run(&pool).await.unwrap();
    sqlx::raw_sql(
        "INSERT INTO users (id, handle, email, password_hash) VALUES
        ('00000000-0000-0000-0000-000000000001', 'user_one', 'one@example.test', 'hash'),
        ('00000000-0000-0000-0000-000000000002', 'user_two', 'two@example.test', 'hash'),
        ('00000000-0000-0000-0000-000000000003', 'user_three', 'three@example.test', 'hash'),
        ('00000000-0000-0000-0000-000000000004', 'user_four', 'four@example.test', 'hash');",
    )
    .execute(&pool)
    .await
    .unwrap();
    postgres::MIGRATOR.run(&pool).await.unwrap();
    postgres::MIGRATOR.run(&pool).await.unwrap();
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM users")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(count, 4);

    sqlx::raw_sql(r#"
        INSERT INTO taste_adult_answers VALUES
          ('00000000-0000-0000-0000-000000000001', 'confirmed', now()),
          ('00000000-0000-0000-0000-000000000002', 'confirmed', now()),
          ('00000000-0000-0000-0000-000000000003', 'refused', now());
        INSERT INTO taste_memberships VALUES
          ('10000000-0000-0000-0000-000000000001', '00000000-0000-0000-0000-000000000001', 'one', 'city', 'en', 'open', '{}', 'v1', now(), true, false, 0, now(), NULL),
          ('10000000-0000-0000-0000-000000000002', '00000000-0000-0000-0000-000000000002', 'two', 'city', 'en', 'open', '{}', 'v1', now(), true, false, 0, now(), NULL),
          ('10000000-0000-0000-0000-000000000003', '00000000-0000-0000-0000-000000000003', 'three', 'city', 'en', 'open', '{}', 'v1', now(), false, true, 1, now(), NULL),
          ('10000000-0000-0000-0000-000000000004', '00000000-0000-0000-0000-000000000001', 'one', 'city', 'en', 'open', '{}', 'v1', now(), true, false, 0, now(), now());
        INSERT INTO taste_cards VALUES ('20000000-0000-0000-0000-000000000001', 1, 'en', 'description', '\x01', 'rights', NULL);
        INSERT INTO taste_answers VALUES ('10000000-0000-0000-0000-000000000001', '20000000-0000-0000-0000-000000000001', 'like', 'tone', now()),
          ('10000000-0000-0000-0000-000000000002', '20000000-0000-0000-0000-000000000001', 'skip', NULL, now());
        INSERT INTO devices (id, user_id, platform) VALUES ('60000000-0000-0000-0000-000000000001', '00000000-0000-0000-0000-000000000001', 'android');
        INSERT INTO taste_answer_revisions VALUES ('10000000-0000-0000-0000-000000000001', '20000000-0000-0000-0000-000000000001', '60000000-0000-0000-0000-000000000001', 0);
        INSERT INTO taste_rounds VALUES (1, 18446744073709551615, 'v1', false, 'reserved', NULL, NULL, 0, now(), NULL, now() + interval '144 hours');
        INSERT INTO taste_round_snapshot VALUES (1, '10000000-0000-0000-0000-000000000001', 0, '{}'), (1, '10000000-0000-0000-0000-000000000002', 0, '{}');
        INSERT INTO taste_waits VALUES ('10000000-0000-0000-0000-000000000001', 0), ('10000000-0000-0000-0000-000000000002', 1);
        INSERT INTO taste_introductions VALUES ('30000000-0000-0000-0000-000000000001', 1, '00000000-0000-0000-0000-000000000001', '00000000-0000-0000-0000-000000000002', '10000000-0000-0000-0000-000000000001', '10000000-0000-0000-0000-000000000002', now(), now() + interval '144 hours');
        INSERT INTO taste_introduction_sides (introduction_id, round_number, membership_id, user_id, other_user_id, other_nickname, reply) VALUES
          ('30000000-0000-0000-0000-000000000001', 1, '10000000-0000-0000-0000-000000000001', '00000000-0000-0000-0000-000000000001', '00000000-0000-0000-0000-000000000002', 'two', 'interested'),
          ('30000000-0000-0000-0000-000000000001', 1, '10000000-0000-0000-0000-000000000002', '00000000-0000-0000-0000-000000000002', '00000000-0000-0000-0000-000000000001', 'one', NULL);
        INSERT INTO taste_introduction_scores VALUES ('30000000-0000-0000-0000-000000000001', '10000000-0000-0000-0000-000000000001', '10000000-0000-0000-0000-000000000002', 'taste', 42);
        INSERT INTO taste_introduction_likes VALUES ('30000000-0000-0000-0000-000000000001', 1, '20000000-0000-0000-0000-000000000001');
        INSERT INTO conversations (id, kind, direct_key) VALUES ('40000000-0000-0000-0000-000000000001', 'direct', 'test-key');
        INSERT INTO taste_matches VALUES ('00000000-0000-0000-0000-000000000001', '00000000-0000-0000-0000-000000000002', '40000000-0000-0000-0000-000000000001', now());
    "#).execute(&pool).await.unwrap();

    // Each statement is rolled back, including those expected to succeed.
    for (sql, expected) in [
        (
            "INSERT INTO taste_adult_answers VALUES ('00000000-0000-0000-0000-000000000004', 'refused', now())",
            None,
        ),
        (
            "INSERT INTO taste_adult_answers VALUES ('00000000-0000-0000-0000-000000000001', 'refused', now())",
            Some("taste_adult_answers_pkey"),
        ),
        (
            "INSERT INTO taste_memberships VALUES ('10000000-0000-0000-0000-000000000005', '00000000-0000-0000-0000-000000000004', 'four', 'city', 'en', 'open', '{}', 'v1', now(), true, false, 0, now(), NULL)",
            Some("taste_memberships_adult_answer_fkey"),
        ),
        (
            "UPDATE taste_memberships SET left_at = NULL WHERE id = '10000000-0000-0000-0000-000000000004'",
            Some("taste_memberships_open_user"),
        ),
        (
            "UPDATE taste_memberships SET user_id = '00000000-0000-0000-0000-000000000099' WHERE id = '10000000-0000-0000-0000-000000000004'",
            Some("taste_memberships_user_id_fkey"),
        ),
        (
            "UPDATE taste_memberships SET generation = -1",
            Some("taste_memberships_generation_check"),
        ),
        (
            "UPDATE taste_adult_answers SET answer = 'unknown'",
            Some("taste_adult_answers_answer_check"),
        ),
        (
            "UPDATE taste_memberships SET humour_tags = ARRAY['a','b','c','d']",
            Some("taste_memberships_humour_tags_check"),
        ),
        (
            "UPDATE taste_memberships SET left_at = joined_at - interval '1 second'",
            Some("taste_memberships_left_at_check"),
        ),
        ("UPDATE taste_memberships SET paused = true", None),
        (
            "UPDATE taste_cards SET position = 0",
            Some("taste_cards_position_check"),
        ),
        ("UPDATE taste_cards SET position = 2", None),
        (
            "INSERT INTO taste_answers SELECT * FROM taste_answers LIMIT 1",
            Some("taste_answers_pkey"),
        ),
        (
            "UPDATE taste_answers SET card_id = '20000000-0000-0000-0000-000000000099' WHERE membership_id = '10000000-0000-0000-0000-000000000002'",
            Some("taste_answers_card_id_fkey"),
        ),
        (
            "UPDATE taste_answers SET answer = 'unknown'",
            Some("taste_answers_answer_check"),
        ),
        (
            "UPDATE taste_answers SET answer = 'skip', tone = 'tone'",
            Some("taste_answers_tone_check"),
        ),
        (
            "UPDATE taste_answers SET answer = 'pass', tone = NULL",
            None,
        ),
        (
            "UPDATE taste_answers SET answer = 'skip', tone = NULL",
            None,
        ),
        (
            "UPDATE taste_answers SET answer = 'none', tone = NULL",
            None,
        ),
        (
            "UPDATE taste_answers SET answer = 'like', tone = NULL",
            None,
        ),
        (
            "UPDATE taste_answer_revisions SET revision = -1",
            Some("taste_answer_revisions_revision_check"),
        ),
        ("UPDATE taste_answer_revisions SET revision = 1", None),
        (
            "UPDATE taste_answer_revisions SET device_id = '60000000-0000-0000-0000-000000000099'",
            Some("taste_answer_revisions_device_id_fkey"),
        ),
        (
            "INSERT INTO taste_answer_revisions SELECT * FROM taste_answer_revisions",
            Some("taste_answer_revisions_pkey"),
        ),
        (
            "UPDATE taste_rounds SET seed = 18446744073709551616",
            Some("taste_rounds_seed_check"),
        ),
        (
            "UPDATE taste_rounds SET seed = -1",
            Some("taste_rounds_seed_check"),
        ),
        (
            "UPDATE taste_rounds SET number = 0",
            Some("taste_rounds_number_check"),
        ),
        (
            "UPDATE taste_rounds SET fence = -1",
            Some("taste_rounds_fence_check"),
        ),
        (
            "UPDATE taste_rounds SET state = 'bad'",
            Some("taste_rounds_state_check"),
        ),
        (
            "UPDATE taste_rounds SET state = 'completed'",
            Some("taste_rounds_completed_check"),
        ),
        (
            "UPDATE taste_rounds SET lease_owner = '60000000-0000-0000-0000-000000000001'",
            Some("taste_rounds_lease_check"),
        ),
        (
            "UPDATE taste_rounds SET state = 'completed', completed_at = now()",
            None,
        ),
        (
            "INSERT INTO taste_round_snapshot SELECT * FROM taste_round_snapshot LIMIT 1",
            Some("taste_round_snapshot_pkey"),
        ),
        (
            "UPDATE taste_round_snapshot SET membership_id = '10000000-0000-0000-0000-000000000099' WHERE membership_id = '10000000-0000-0000-0000-000000000001'",
            Some("taste_round_snapshot_membership_id_fkey"),
        ),
        (
            "UPDATE taste_round_snapshot SET generation = -1",
            Some("taste_round_snapshot_generation_check"),
        ),
        (
            "INSERT INTO taste_waits SELECT * FROM taste_waits LIMIT 1",
            Some("taste_waits_pkey"),
        ),
        (
            "UPDATE taste_waits SET rounds = -1",
            Some("taste_waits_rounds_check"),
        ),
        ("UPDATE taste_waits SET rounds = 2", None),
        (
            "UPDATE taste_introductions SET user_a = user_b",
            Some("taste_introductions_users_check"),
        ),
        (
            "UPDATE taste_introduction_scores SET trial_group = 'bad'",
            Some("taste_introduction_scores_trial_group_check"),
        ),
        (
            "UPDATE taste_introductions SET closes_at = created_at",
            Some("taste_introductions_closes_at_check"),
        ),
        (
            "UPDATE taste_introduction_scores SET trial_group = 'random', score = 0",
            None,
        ),
        (
            "UPDATE taste_introduction_scores SET membership_b = membership_a",
            Some("taste_introduction_scores_memberships_check"),
        ),
        (
            "DELETE FROM taste_introduction_scores; UPDATE taste_introduction_sides SET round_number = 999",
            Some("taste_sides_round_fkey"),
        ),
        (
            "UPDATE taste_introduction_sides SET reply = 'bad'",
            Some("taste_introduction_sides_reply_check"),
        ),
        (
            "UPDATE taste_introduction_sides SET other_user_id = user_id",
            Some("taste_introduction_sides_users_check"),
        ),
        (
            "DELETE FROM taste_introduction_scores; UPDATE taste_introduction_sides SET membership_id = '10000000-0000-0000-0000-000000000003' WHERE user_id = '00000000-0000-0000-0000-000000000001'",
            Some("taste_sides_membership_fkey"),
        ),
        (
            "UPDATE taste_introduction_sides SET reply = 'not_now'",
            None,
        ),
        (
            "INSERT INTO taste_introduction_likes SELECT * FROM taste_introduction_likes",
            Some("taste_introduction_likes_pkey"),
        ),
        (
            "UPDATE taste_introduction_likes SET card_id = '20000000-0000-0000-0000-000000000099'",
            Some("taste_introduction_likes_card_id_fkey"),
        ),
        (
            "UPDATE taste_introduction_likes SET position = 4",
            Some("taste_introduction_likes_position_check"),
        ),
        ("UPDATE taste_introduction_likes SET position = 3", None),
        (
            "INSERT INTO taste_matches SELECT * FROM taste_matches",
            Some("taste_matches_pkey"),
        ),
        (
            "UPDATE taste_matches SET user_a = user_b",
            Some("taste_matches_users_check"),
        ),
        (
            "INSERT INTO taste_introductions VALUES ('30000000-0000-0000-0000-000000000002', 1, '00000000-0000-0000-0000-000000000001', '00000000-0000-0000-0000-000000000002', '10000000-0000-0000-0000-000000000001', '10000000-0000-0000-0000-000000000002', now(), now() + interval '144 hours')",
            Some("taste_introductions_pair"),
        ),
        (
            "INSERT INTO taste_introductions VALUES ('30000000-0000-0000-0000-000000000002', 1, '00000000-0000-0000-0000-000000000002', '00000000-0000-0000-0000-000000000003', '10000000-0000-0000-0000-000000000002', '10000000-0000-0000-0000-000000000003', now(), now() + interval '144 hours'); INSERT INTO taste_introduction_sides (introduction_id, round_number, membership_id, user_id, other_user_id, other_nickname) VALUES ('30000000-0000-0000-0000-000000000002', 1, '10000000-0000-0000-0000-000000000002', '00000000-0000-0000-0000-000000000002', '00000000-0000-0000-0000-000000000003', 'three')",
            Some("taste_introduction_sides_round_number_user_id_key"),
        ),
    ] {
        let mut tx = pool.begin().await.unwrap();
        let result = sqlx::raw_sql(sql).execute(&mut *tx).await;
        match expected {
            None => {
                result.unwrap();
            }
            Some(name) => {
                let error = result.unwrap_err();
                assert_eq!(
                    error.as_database_error().unwrap().constraint(),
                    Some(name),
                    "{sql}: {error}"
                );
            }
        }
        tx.rollback().await.unwrap();
    }
    // The second introduction has the first introduction's second person on side A.
    let mut tx = pool.begin().await.unwrap();
    sqlx::query("INSERT INTO taste_introductions VALUES ('30000000-0000-0000-0000-000000000002', 1, '00000000-0000-0000-0000-000000000002', '00000000-0000-0000-0000-000000000003', '10000000-0000-0000-0000-000000000002', '10000000-0000-0000-0000-000000000003', now(), now() + interval '144 hours')")
        .execute(&mut *tx).await.unwrap();
    let error = sqlx::query("INSERT INTO taste_introduction_sides (introduction_id, round_number, membership_id, user_id, other_user_id, other_nickname) VALUES ('30000000-0000-0000-0000-000000000002', 1, '10000000-0000-0000-0000-000000000002', '00000000-0000-0000-0000-000000000002', '00000000-0000-0000-0000-000000000003', 'three')")
        .execute(&mut *tx).await.unwrap_err();
    assert_eq!(
        error.as_database_error().unwrap().constraint(),
        Some("taste_introduction_sides_round_number_user_id_key")
    );
    tx.rollback().await.unwrap();

    // Distinct rows must still respect the non-primary unique keys.
    for (sql, expected) in [
        (
            "INSERT INTO taste_cards VALUES ('20000000-0000-0000-0000-000000000002', 1, 'en', 'description', '\\x02', 'rights', NULL)",
            Some("taste_cards_position_key"),
        ),
        (
            "INSERT INTO taste_introduction_likes VALUES ('30000000-0000-0000-0000-000000000001', 2, '20000000-0000-0000-0000-000000000001')",
            Some("taste_introduction_likes_introduction_id_card_id_key"),
        ),
        (
            "INSERT INTO taste_matches VALUES ('00000000-0000-0000-0000-000000000002', '00000000-0000-0000-0000-000000000003', '40000000-0000-0000-0000-000000000001', now())",
            Some("taste_matches_conversation_id_key"),
        ),
    ] {
        let mut tx = pool.begin().await.unwrap();
        let error = sqlx::query(sql).execute(&mut *tx).await.unwrap_err();
        assert_eq!(
            error.as_database_error().unwrap().constraint(),
            expected,
            "{sql}: {error}"
        );
        tx.rollback().await.unwrap();
    }
    // The same keys accept different values when no existing row owns them.
    let mut tx = pool.begin().await.unwrap();
    sqlx::raw_sql("INSERT INTO taste_cards VALUES ('20000000-0000-0000-0000-000000000002', 2, 'en', 'description', '\\x02', 'rights', NULL); INSERT INTO taste_introduction_likes VALUES ('30000000-0000-0000-0000-000000000001', 2, '20000000-0000-0000-0000-000000000002'); INSERT INTO conversations (id, kind, direct_key) VALUES ('40000000-0000-0000-0000-000000000002', 'direct', 'test-key-2'); INSERT INTO taste_matches VALUES ('00000000-0000-0000-0000-000000000002', '00000000-0000-0000-0000-000000000003', '40000000-0000-0000-0000-000000000002', now())")
        .execute(&mut *tx).await.unwrap();
    tx.rollback().await.unwrap();
    // Guarded writes are needed because revisions and lease fences are stored values.
    let mut tx = pool.begin().await.unwrap();
    let write = "WITH accepted AS (UPDATE taste_answer_revisions SET revision = $1 WHERE membership_id = '10000000-0000-0000-0000-000000000001' AND card_id = '20000000-0000-0000-0000-000000000001' AND device_id = '60000000-0000-0000-0000-000000000001' AND revision < $1 RETURNING membership_id, card_id) UPDATE taste_answers SET answer = $2, tone = NULL FROM accepted WHERE taste_answers.membership_id = accepted.membership_id AND taste_answers.card_id = accepted.card_id";
    let changed = sqlx::query(write)
        .bind(2_i64)
        .bind("none")
        .execute(&mut *tx)
        .await
        .unwrap()
        .rows_affected();
    assert_eq!(changed, 1);
    let stale = sqlx::query(write)
        .bind(1_i64)
        .bind("like")
        .execute(&mut *tx)
        .await
        .unwrap()
        .rows_affected();
    assert_eq!(stale, 0);
    let answer: (String, i64) = sqlx::query_as("SELECT a.answer, r.revision FROM taste_answers a JOIN taste_answer_revisions r USING (membership_id, card_id) WHERE a.membership_id = '10000000-0000-0000-0000-000000000001'")
        .fetch_one(&mut *tx).await.unwrap();
    assert_eq!(answer, ("none".to_owned(), 2));
    let acquired = sqlx::query("UPDATE taste_rounds SET lease_owner = '60000000-0000-0000-0000-000000000001', lease_until = now() + interval '1 minute', fence = fence + 1 WHERE number = 1 AND lease_owner IS NULL")
        .execute(&mut *tx).await.unwrap().rows_affected();
    assert_eq!(acquired, 1);
    let stale = sqlx::query("UPDATE taste_rounds SET state = 'completed', completed_at = now() WHERE number = 1 AND fence = 0")
        .execute(&mut *tx).await.unwrap().rows_affected();
    assert_eq!(stale, 0);
    tx.rollback().await.unwrap();

    // Only one reservation may exist, and completion releases it.
    let mut tx = pool.begin().await.unwrap();
    let error = sqlx::query("INSERT INTO taste_rounds VALUES (2, 1, 'v1', true, 'reserved', NULL, NULL, 0, now(), NULL, now() + interval '144 hours')")
        .execute(&mut *tx).await.unwrap_err();
    assert_eq!(
        error.as_database_error().unwrap().constraint(),
        Some("taste_rounds_one_reserved")
    );
    tx.rollback().await.unwrap();
    let mut tx = pool.begin().await.unwrap();
    sqlx::raw_sql("UPDATE taste_rounds SET state = 'completed', completed_at = now() WHERE number = 1; INSERT INTO taste_rounds VALUES (2, 1, 'v1', true, 'reserved', NULL, NULL, 0, now(), NULL, now() + interval '144 hours')")
        .execute(&mut *tx).await.unwrap();
    tx.rollback().await.unwrap();

    // A round cannot be removed until its sides are gone; pair history then survives.
    let mut tx = pool.begin().await.unwrap();
    sqlx::query(
        "UPDATE taste_rounds SET state = 'completed', completed_at = now() WHERE number = 1",
    )
    .execute(&mut *tx)
    .await
    .unwrap();
    let error = sqlx::query("DELETE FROM taste_rounds WHERE number = 1")
        .execute(&mut *tx)
        .await
        .unwrap_err();
    assert_eq!(
        error.as_database_error().unwrap().constraint(),
        Some("taste_sides_round_fkey")
    );
    tx.rollback().await.unwrap();
    let mut tx = pool.begin().await.unwrap();
    sqlx::raw_sql("UPDATE taste_rounds SET state = 'completed', completed_at = now() WHERE number = 1; DELETE FROM taste_introduction_sides; DELETE FROM taste_rounds WHERE number = 1")
        .execute(&mut *tx).await.unwrap();
    let history: (Option<i64>, String, String) = sqlx::query_as("SELECT round_number, user_a::text, user_b::text FROM taste_introductions WHERE id = '30000000-0000-0000-0000-000000000001'")
        .fetch_one(&mut *tx).await.unwrap();
    assert_eq!(
        history,
        (
            None,
            "00000000-0000-0000-0000-000000000001".to_owned(),
            "00000000-0000-0000-0000-000000000002".to_owned()
        )
    );
    tx.rollback().await.unwrap();

    // The close time remains 144 elapsed hours across a daylight-saving change.
    let mut tx = pool.begin().await.unwrap();
    sqlx::raw_sql("SET LOCAL TIME ZONE 'America/New_York'; UPDATE taste_introductions SET created_at = '2026-03-07 12:00:00-05', closes_at = '2026-03-13 13:00:00-04'")
        .execute(&mut *tx).await.unwrap();
    tx.rollback().await.unwrap();

    // A populated fixture supplies an accepted primary key for each table.
    for (sql, expected) in [
        (
            "INSERT INTO taste_memberships SELECT * FROM taste_memberships LIMIT 1",
            Some("taste_memberships_pkey"),
        ),
        (
            "INSERT INTO taste_cards SELECT * FROM taste_cards LIMIT 1",
            Some("taste_cards_pkey"),
        ),
        (
            "INSERT INTO taste_answers SELECT * FROM taste_answers LIMIT 1",
            Some("taste_answers_pkey"),
        ),
        (
            "INSERT INTO taste_answer_revisions SELECT * FROM taste_answer_revisions LIMIT 1",
            Some("taste_answer_revisions_pkey"),
        ),
        (
            "INSERT INTO taste_rounds SELECT * FROM taste_rounds LIMIT 1",
            Some("taste_rounds_pkey"),
        ),
        (
            "INSERT INTO taste_round_snapshot SELECT * FROM taste_round_snapshot LIMIT 1",
            Some("taste_round_snapshot_pkey"),
        ),
        (
            "INSERT INTO taste_waits SELECT * FROM taste_waits LIMIT 1",
            Some("taste_waits_pkey"),
        ),
        (
            "INSERT INTO taste_introductions SELECT * FROM taste_introductions LIMIT 1",
            Some("taste_introductions_pkey"),
        ),
        (
            "INSERT INTO taste_introduction_scores SELECT * FROM taste_introduction_scores LIMIT 1",
            Some("taste_introduction_scores_pkey"),
        ),
        (
            "INSERT INTO taste_introduction_sides (introduction_id, round_number, membership_id, user_id, other_user_id, other_nickname, reply) SELECT introduction_id, round_number, membership_id, user_id, other_user_id, other_nickname, reply FROM taste_introduction_sides LIMIT 1",
            Some("taste_introduction_sides_pkey"),
        ),
        (
            "INSERT INTO taste_introduction_likes SELECT * FROM taste_introduction_likes LIMIT 1",
            Some("taste_introduction_likes_pkey"),
        ),
        (
            "INSERT INTO taste_matches SELECT * FROM taste_matches LIMIT 1",
            Some("taste_matches_pkey"),
        ),
    ] {
        let mut tx = pool.begin().await.unwrap();
        let error = sqlx::query(sql).execute(&mut *tx).await.unwrap_err();
        assert_eq!(
            error.as_database_error().unwrap().constraint(),
            expected,
            "{sql}: {error}"
        );
        tx.rollback().await.unwrap();
    }
    // Existing fixture rows demonstrate the accepted side of each reference. Mutating
    // one reference at a time proves that a missing target is refused.
    for (sql, expected) in [
        (
            "UPDATE taste_answers SET membership_id = '10000000-0000-0000-0000-000000000099' WHERE membership_id = '10000000-0000-0000-0000-000000000002'",
            Some("taste_answers_membership_id_fkey"),
        ),
        (
            "UPDATE taste_answer_revisions SET membership_id = '10000000-0000-0000-0000-000000000099'",
            Some("taste_answer_revisions_membership_id_fkey"),
        ),
        (
            "UPDATE taste_answer_revisions SET card_id = '20000000-0000-0000-0000-000000000099'",
            Some("taste_answer_revisions_card_id_fkey"),
        ),
        (
            "UPDATE taste_answer_revisions SET membership_id = '10000000-0000-0000-0000-000000000003'",
            Some("taste_answer_revisions_answer_fkey"),
        ),
        (
            "UPDATE taste_round_snapshot SET round_number = 999",
            Some("taste_round_snapshot_round_number_fkey"),
        ),
        (
            "UPDATE taste_waits SET membership_id = '10000000-0000-0000-0000-000000000099' WHERE membership_id = '10000000-0000-0000-0000-000000000001'",
            Some("taste_waits_membership_id_fkey"),
        ),
        (
            "DELETE FROM taste_introduction_sides; UPDATE taste_introductions SET round_number = 999",
            Some("taste_introductions_round_number_fkey"),
        ),
        (
            "DELETE FROM taste_introduction_sides; UPDATE taste_introductions SET user_a = '00000000-0000-0000-0000-000000000000'",
            Some("taste_introductions_user_a_fkey"),
        ),
        (
            "DELETE FROM taste_introduction_sides; UPDATE taste_introductions SET user_b = '00000000-0000-0000-0000-000000000099'",
            Some("taste_introductions_user_b_fkey"),
        ),
        (
            "UPDATE taste_introductions SET membership_a = '10000000-0000-0000-0000-000000000003'",
            Some("taste_introductions_membership_a_fkey"),
        ),
        (
            "UPDATE taste_introductions SET membership_b = '10000000-0000-0000-0000-000000000003'",
            Some("taste_introductions_membership_b_fkey"),
        ),
        (
            "UPDATE taste_introduction_scores SET introduction_id = '30000000-0000-0000-0000-000000000099'",
            Some("taste_introduction_scores_introduction_id_fkey"),
        ),
        (
            "UPDATE taste_introduction_scores SET membership_a = '10000000-0000-0000-0000-000000000099'",
            Some("taste_scores_side_a_fkey"),
        ),
        (
            "UPDATE taste_introduction_scores SET membership_a = '10000000-0000-0000-0000-000000000003'",
            Some("taste_scores_side_a_fkey"),
        ),
        (
            "UPDATE taste_introduction_scores SET membership_b = '10000000-0000-0000-0000-000000000099'",
            Some("taste_scores_side_b_fkey"),
        ),
        (
            "UPDATE taste_introduction_scores SET membership_b = '10000000-0000-0000-0000-000000000003'",
            Some("taste_scores_side_b_fkey"),
        ),
        (
            "DELETE FROM taste_introduction_scores; UPDATE taste_introduction_sides SET introduction_id = '30000000-0000-0000-0000-000000000099'",
            Some("taste_sides_round_fkey"),
        ),
        (
            "UPDATE taste_introduction_sides SET other_user_id = '00000000-0000-0000-0000-000000000003' WHERE user_id = '00000000-0000-0000-0000-000000000001'",
            Some("taste_sides_pair_fkey"),
        ),
        (
            "UPDATE taste_introduction_likes SET introduction_id = '30000000-0000-0000-0000-000000000099'",
            Some("taste_introduction_likes_introduction_id_fkey"),
        ),
        (
            "UPDATE taste_matches SET user_a = '00000000-0000-0000-0000-000000000000'",
            Some("taste_matches_user_a_fkey"),
        ),
        (
            "UPDATE taste_matches SET user_b = '00000000-0000-0000-0000-000000000099'",
            Some("taste_matches_user_b_fkey"),
        ),
        (
            "UPDATE taste_matches SET conversation_id = '40000000-0000-0000-0000-000000000099'",
            Some("taste_matches_conversation_id_fkey"),
        ),
    ] {
        let mut tx = pool.begin().await.unwrap();
        let error = sqlx::raw_sql(sql).execute(&mut *tx).await.unwrap_err();
        assert_eq!(
            error.as_database_error().unwrap().constraint(),
            expected,
            "{sql}: {error}"
        );
        tx.rollback().await.unwrap();
    }
    // Check every required column against NULL on a populated table.
    for table in [
        "taste_adult_answers",
        "taste_memberships",
        "taste_cards",
        "taste_answers",
        "taste_answer_revisions",
        "taste_rounds",
        "taste_round_snapshot",
        "taste_waits",
        "taste_introductions",
        "taste_introduction_scores",
        "taste_introduction_sides",
        "taste_introduction_likes",
        "taste_matches",
    ] {
        let columns: Vec<String> = sqlx::query_scalar("SELECT column_name::text FROM information_schema.columns WHERE table_schema = current_schema() AND table_name = $1 AND is_nullable = 'NO' AND is_generated = 'NEVER'")
            .bind(table).fetch_all(&pool).await.unwrap();
        for column in columns {
            let mut tx = pool.begin().await.unwrap();
            let sql: String =
                sqlx::query_scalar("SELECT format('UPDATE %I SET %I = NULL', $1::text, $2::text)")
                    .bind(table)
                    .bind(&column)
                    .fetch_one(&mut *tx)
                    .await
                    .unwrap();
            let error = sqlx::query(sqlx::AssertSqlSafe(sql.as_str()))
                .execute(&mut *tx)
                .await
                .unwrap_err();
            let pg = error
                .as_database_error()
                .unwrap()
                .downcast_ref::<sqlx::postgres::PgDatabaseError>();
            assert_eq!(pg.code(), "23502", "{sql}: {error}");
            assert_eq!(pg.column(), Some(column.as_str()), "{sql}: {error}");
            tx.rollback().await.unwrap();
        }
    }
    sqlx::query("DELETE FROM taste_memberships WHERE id = '10000000-0000-0000-0000-000000000001'")
        .execute(&pool)
        .await
        .unwrap();
    for (table, expected) in [
        ("taste_memberships", 3),
        ("taste_answers", 1),
        ("taste_answer_revisions", 0),
        ("taste_round_snapshot", 1),
        ("taste_waits", 1),
        ("taste_introduction_scores", 0),
        ("taste_introduction_sides", 1),
        ("taste_introduction_likes", 1),
        ("taste_introductions", 1),
        ("users", 4),
    ] {
        let count: i64 =
            sqlx::query_scalar(sqlx::AssertSqlSafe(format!("SELECT count(*) FROM {table}")))
                .fetch_one(&pool)
                .await
                .unwrap();
        assert_eq!(count, expected, "{table}");
    }
    sqlx::query(
        "DELETE FROM taste_memberships WHERE user_id = '00000000-0000-0000-0000-000000000001'",
    )
    .execute(&pool)
    .await
    .unwrap();
    let answer: String = sqlx::query_scalar("SELECT answer FROM taste_adult_answers WHERE user_id = '00000000-0000-0000-0000-000000000001'")
        .fetch_one(&pool).await.unwrap();
    assert_eq!(answer, "confirmed");
    // A new period may meet a prior counterpart after the old period is removed.
    let mut tx = pool.begin().await.unwrap();
    sqlx::raw_sql("INSERT INTO taste_memberships VALUES ('10000000-0000-0000-0000-000000000005', '00000000-0000-0000-0000-000000000001', 'one', 'city', 'en', 'open', '{}', 'v1', now(), true, false, 0, now(), NULL); UPDATE taste_rounds SET state = 'completed', completed_at = now() WHERE number = 1; INSERT INTO taste_rounds VALUES (2, 1, 'v1', false, 'reserved', NULL, NULL, 0, now(), NULL, now() + interval '144 hours'); INSERT INTO taste_introductions VALUES ('30000000-0000-0000-0000-000000000002', 2, '00000000-0000-0000-0000-000000000001', '00000000-0000-0000-0000-000000000002', '10000000-0000-0000-0000-000000000005', '10000000-0000-0000-0000-000000000002', now(), now() + interval '144 hours')")
        .execute(&mut *tx).await.unwrap();
    tx.rollback().await.unwrap();
    let (nickname, reply): (String, Option<String>) = sqlx::query_as(
        "SELECT other_nickname, reply FROM taste_introduction_sides WHERE user_id = '00000000-0000-0000-0000-000000000002'",
    ).fetch_one(&pool).await.unwrap();
    assert_eq!(nickname, "one");
    assert_eq!(reply, None);
    pool.close().await;
}
