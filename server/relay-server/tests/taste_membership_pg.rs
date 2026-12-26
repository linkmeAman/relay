#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
use relay_domain::{UserId, UuidV7Generator};
use relay_server::{
    config::DatabaseConfig,
    infrastructure::postgres::{
        self, PgUnitOfWork, conversations::PgConversationRepository, taste::PgTasteRepository,
        users::PgUserRepository,
    },
    modules::{
        taste::{AdultAnswer, JoinOutcome, Profile, TasteError, TasteService},
        uow::{EligibilityBarrier, UnitOfWork},
        users::UserService,
    },
};
use std::{sync::Arc, time::Duration};
use testcontainers_modules::{
    postgres::Postgres,
    testcontainers::{ImageExt, runners::AsyncRunner},
};
use uuid::Uuid;

fn profile() -> Profile {
    Profile {
        nickname: " Person ".into(),
        city: " City ".into(),
        language: "en".into(),
        intent: "open".into(),
        humour_tags: vec!["dry".into()],
    }
}

#[tokio::test]
async fn membership_periods_refusals_and_generations() {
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
    let alice = UserId(Uuid::now_v7());
    let bob = UserId(Uuid::now_v7());
    for (id, handle) in [(alice, "alice"), (bob, "bob")] {
        sqlx::query!(
            "INSERT INTO users (id, handle, email, password_hash) VALUES ($1, $2, $3, 'hash')",
            id.0,
            handle,
            format!("{handle}@example.test")
        )
        .execute(&pool)
        .await
        .unwrap();
    }
    let service = Arc::new(TasteService::new(
        PgUnitOfWork::new(pool.clone()),
        PgTasteRepository,
        PgConversationRepository,
        UserService::new(PgUserRepository::new(pool.clone())),
        UuidV7Generator,
    ));
    let join = |user| service.join(user, None, AdultAnswer::Confirmed, "1", false, profile());
    let (a, b) = tokio::join!(join(alice), join(alice));
    let JoinOutcome::Joined(first) = a.unwrap() else {
        panic!()
    };
    assert_eq!(b.unwrap(), JoinOutcome::Joined(first.clone()));
    assert_eq!(first.profile.nickname, "Person");
    assert!(!first.introductions);
    assert_eq!(first.generation, 0);
    let stored = sqlx::query!("SELECT m.paused, m.introductions_enabled, m.consent_version, a.answer FROM taste_memberships m JOIN taste_adult_answers a ON a.user_id = m.user_id WHERE m.id = $1", first.id).fetch_one(&pool).await.unwrap();
    assert_eq!(
        (
            stored.paused,
            stored.introductions_enabled,
            stored.consent_version.as_str(),
            stored.answer.as_str()
        ),
        (false, false, "1", "confirmed")
    );
    assert_eq!(
        service
            .join(
                bob,
                Some(first.id),
                AdultAnswer::Confirmed,
                "1",
                false,
                profile()
            )
            .await
            .unwrap(),
        JoinOutcome::Stale { newest: None }
    );
    assert_eq!(
        sqlx::query_scalar!(
            "SELECT count(*) AS \"count!\" FROM taste_adult_answers WHERE user_id = $1 /* stale */",
            bob.0
        )
        .fetch_one(&pool)
        .await
        .unwrap(),
        0
    );
    assert_eq!(
        service
            .set_paused(alice, first.id, 0, false)
            .await
            .unwrap()
            .generation,
        0
    );
    assert_eq!(
        service
            .set_paused(alice, first.id, 0, true)
            .await
            .unwrap()
            .generation,
        1
    );
    assert!(
        sqlx::query_scalar!(
            "SELECT paused FROM taste_memberships WHERE id = $1 /* paused readback */",
            first.id
        )
        .fetch_one(&pool)
        .await
        .unwrap()
    );
    assert_eq!(
        service
            .set_introductions(alice, first.id, 1, true)
            .await
            .unwrap()
            .generation,
        2
    );
    assert_eq!(
        service
            .set_introductions(alice, first.id, 0, true)
            .await
            .unwrap()
            .generation,
        2
    );
    assert_eq!(
        service
            .update_profile(alice, first.id, 0, profile())
            .await
            .unwrap()
            .generation,
        2
    );
    assert_eq!(
        service
            .set_introductions(alice, first.id, 2, false)
            .await
            .unwrap()
            .generation,
        3
    );
    assert_eq!(
        service.set_introductions(alice, first.id, 1, true).await,
        Err(TasteError::Stale)
    );
    assert!(
        !service
            .membership(alice)
            .await
            .unwrap()
            .unwrap()
            .introductions
    );
    assert_eq!(
        service
            .set_introductions(alice, first.id, 3, true)
            .await
            .unwrap()
            .generation,
        4
    );
    let mut changed = profile();
    changed.city = "Elsewhere".into();
    assert_eq!(
        service
            .update_profile(alice, first.id, 4, changed)
            .await
            .unwrap()
            .generation,
        5
    );
    assert_eq!(
        service.set_paused(bob, first.id, 0, true).await,
        Err(TasteError::NotMember)
    );
    assert_eq!(
        service.set_introductions(bob, first.id, 0, true).await,
        Err(TasteError::NotMember)
    );
    assert_eq!(
        service.update_profile(bob, first.id, 0, profile()).await,
        Err(TasteError::NotMember)
    );
    assert_eq!(
        service.leave(bob, first.id).await,
        Err(TasteError::NotMember)
    );
    service.leave(alice, first.id).await.unwrap();
    service.leave(alice, first.id).await.unwrap();
    let old = sqlx::query!(
        "SELECT generation, left_at IS NOT NULL AS \"left!\" FROM taste_memberships WHERE id = $1",
        first.id
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!((old.generation, old.left), (6, true));
    assert_eq!(
        join(alice).await.unwrap(),
        JoinOutcome::Stale {
            newest: Some(first.id)
        }
    );
    let JoinOutcome::Joined(second) = service
        .join(
            alice,
            Some(first.id),
            AdultAnswer::Confirmed,
            "1",
            false,
            profile(),
        )
        .await
        .unwrap()
    else {
        panic!()
    };
    assert_ne!(first.id, second.id);
    assert_eq!(
        service.set_paused(alice, first.id, 0, false).await,
        Err(TasteError::NotMember)
    );
    assert_eq!(
        service.update_profile(alice, first.id, 0, profile()).await,
        Err(TasteError::NotMember)
    );
    assert_eq!(
        service.set_introductions(alice, first.id, 0, false).await,
        Err(TasteError::NotMember)
    );
    assert_eq!(
        service
            .join(alice, None, AdultAnswer::Refused, "", false, profile())
            .await
            .unwrap(),
        JoinOutcome::Refused
    );
    assert_eq!(service.membership(alice).await.unwrap(), None);
    service.leave(alice, second.id).await.unwrap();
    assert_eq!(join(alice).await.unwrap(), JoinOutcome::Refused);
    let count: i64 = sqlx::query_scalar!(
        "SELECT count(*) AS \"count!\" FROM taste_memberships WHERE user_id = $1",
        alice.0
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(count, 2);
    let mut ignored = profile();
    ignored.nickname.clear();
    assert_eq!(
        service
            .join(bob, None, AdultAnswer::Refused, "", false, ignored)
            .await
            .unwrap(),
        JoinOutcome::Refused
    );
    assert_eq!(join(bob).await.unwrap(), JoinOutcome::Refused);
    let refused = sqlx::query!("SELECT answer, (SELECT count(*) FROM taste_memberships WHERE user_id = $1) AS \"periods!\" FROM taste_adult_answers WHERE user_id = $1", bob.0).fetch_one(&pool).await.unwrap();
    assert_eq!((refused.answer.as_str(), refused.periods), ("refused", 0));
    let closed = sqlx::query!("SELECT generation, left_at IS NOT NULL AS \"closed!\" FROM taste_memberships WHERE id = $1", second.id).fetch_one(&pool).await.unwrap();
    assert_eq!((closed.generation, closed.closed), (1, true));
    assert!(!format!("{:?}", profile()).contains("Person"));
    let mut invalid = profile();
    invalid.city = "private\ncity".into();
    let error = invalid.validated().unwrap_err();
    assert!(!format!("{error} {error:?}").contains("private"));

    // A round holding the exclusive barrier prevents a join until it commits.
    let carol = UserId(Uuid::now_v7());
    sqlx::query!("INSERT INTO users (id, handle, email, password_hash) VALUES ($1, 'carol', 'carol@example.test', 'hash')", carol.0).execute(&pool).await.unwrap();
    let uow = PgUnitOfWork::new(pool.clone());
    let mut round = uow.begin().await.unwrap();
    PgConversationRepository
        .lock_exclusive(&mut round)
        .await
        .unwrap();
    let worker = service.clone();
    let joining = tokio::spawn(async move {
        worker
            .join(carol, None, AdultAnswer::Confirmed, "1", false, profile())
            .await
    });
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            let waiting: bool = sqlx::query_scalar!("SELECT EXISTS (SELECT 1 FROM pg_lock_status() WHERE locktype = 'advisory' AND NOT granted) AS \"waiting!\"").fetch_one(&pool).await.unwrap();
            if waiting { break; }
            tokio::task::yield_now().await;
        }
    }).await.unwrap();
    uow.commit(round).await.unwrap();
    let JoinOutcome::Joined(carol_member) = tokio::time::timeout(Duration::from_secs(5), joining)
        .await
        .unwrap()
        .unwrap()
        .unwrap()
    else {
        panic!()
    };
    // A join holds the shared barrier while it waits for the user row.
    let mut change = pool.begin().await.unwrap();
    sqlx::query!("SELECT id FROM users WHERE id = $1 FOR UPDATE", carol.0)
        .fetch_one(&mut *change)
        .await
        .unwrap();
    let worker = service.clone();
    let blocked_join = tokio::spawn(async move {
        worker
            .join(carol, None, AdultAnswer::Confirmed, "1", false, profile())
            .await
    });
    wait_for_row(&pool).await;
    let round_pool = pool.clone();
    let waiting_round = tokio::spawn(async move {
        let round_uow = PgUnitOfWork::new(round_pool);
        let mut tx = round_uow.begin().await.unwrap();
        PgConversationRepository
            .lock_exclusive(&mut tx)
            .await
            .unwrap();
        round_uow.commit(tx).await.unwrap();
    });
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            let waiting: bool = sqlx::query_scalar!("SELECT EXISTS (SELECT 1 FROM pg_lock_status() WHERE NOT granted AND locktype = 'advisory') AS \"waiting!\"").fetch_one(&pool).await.unwrap();
            if waiting { break; }
            tokio::task::yield_now().await;
        }
    }).await.unwrap();
    change.commit().await.unwrap();
    tokio::time::timeout(Duration::from_secs(5), blocked_join)
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    tokio::time::timeout(Duration::from_secs(5), waiting_round)
        .await
        .unwrap()
        .unwrap();
    let (left, joined) = tokio::time::timeout(Duration::from_secs(5), async {
        tokio::join!(
            service.leave(carol, carol_member.id),
            service.join(
                carol,
                Some(carol_member.id),
                AdultAnswer::Confirmed,
                "1",
                false,
                profile()
            )
        )
    })
    .await
    .unwrap();
    left.unwrap();
    let JoinOutcome::Joined(joined) = joined.unwrap() else {
        panic!()
    };
    let current = service.membership(carol).await.unwrap();
    assert!(
        current.is_none() && joined.id == carol_member.id
            || current.is_some_and(|m| m.id == joined.id && m.id != carol_member.id)
    );

    // Each mutation waits for a round, while a read needs neither lock.
    let dave = UserId(Uuid::now_v7());
    sqlx::query!("INSERT INTO users (id, handle, email, password_hash) VALUES ($1, 'dave', 'dave@example.test', 'hash')", dave.0).execute(&pool).await.unwrap();
    let JoinOutcome::Joined(dave_member) = service
        .join(dave, None, AdultAnswer::Confirmed, "1", true, profile())
        .await
        .unwrap()
    else {
        panic!()
    };
    let stored = sqlx::query!("SELECT paused, introductions_enabled, consent_version FROM taste_memberships WHERE id = $1 /* join choices */", dave_member.id).fetch_one(&pool).await.unwrap();
    assert_eq!(
        (
            stored.paused,
            stored.introductions_enabled,
            stored.consent_version.as_str()
        ),
        (false, true, "1")
    );
    for operation in 0..5 {
        let mut round = uow.begin().await.unwrap();
        PgConversationRepository
            .lock_exclusive(&mut round)
            .await
            .unwrap();
        let mut user_lock = pool.begin().await.unwrap();
        sqlx::query!(
            "SELECT id FROM users WHERE id = $1 FOR UPDATE /* read without locks */",
            dave.0
        )
        .fetch_one(&mut *user_lock)
        .await
        .unwrap();
        assert!(
            tokio::time::timeout(Duration::from_secs(2), service.membership(dave))
                .await
                .unwrap()
                .unwrap()
                .is_some()
        );
        let overview =
            tokio::time::timeout(Duration::from_secs(2), service.membership_overview(dave))
                .await
                .unwrap()
                .unwrap();
        assert_eq!(
            overview
                .membership
                .as_ref()
                .map(|m| m.consent_version.as_str()),
            Some("1")
        );
        assert_eq!(overview.newest, Some(dave_member.id));
        assert!(!overview.refused);
        assert_eq!(overview.answered, 0);
        user_lock.rollback().await.unwrap();
        let worker = service.clone();
        let id = dave_member.id;
        let task = tokio::spawn(async move {
            match operation {
                0 => {
                    worker
                        .join(dave, None, AdultAnswer::Confirmed, "1", true, profile())
                        .await
                        .unwrap();
                }
                1 => {
                    let mut p = profile();
                    p.city = "Elsewhere".into();
                    worker.update_profile(dave, id, 0, p).await.unwrap();
                }
                2 => {
                    worker.set_paused(dave, id, 1, true).await.unwrap();
                }
                3 => {
                    worker.set_introductions(dave, id, 2, false).await.unwrap();
                }
                _ => {
                    worker.leave(dave, id).await.unwrap();
                }
            }
        });
        tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                if sqlx::query_scalar!("SELECT EXISTS (SELECT 1 FROM pg_lock_status() WHERE locktype = 'advisory' AND NOT granted) AS \"waiting!\" /* all taste writes */").fetch_one(&pool).await.unwrap() { break; }
                tokio::task::yield_now().await;
            }
        }).await.unwrap();
        uow.commit(round).await.unwrap();
        tokio::time::timeout(Duration::from_secs(5), task)
            .await
            .unwrap()
            .unwrap();
    }

    // A transaction begun before the join must still close its later period.
    let eve = UserId(Uuid::now_v7());
    sqlx::query!("INSERT INTO users (id, handle, email, password_hash) VALUES ($1, 'eve', 'eve@example.test', 'hash')", eve.0).execute(&pool).await.unwrap();
    let mut raw = pool.begin().await.unwrap();
    sqlx::query!(
        "SELECT id FROM users WHERE id = $1 FOR NO KEY UPDATE /* refusal race */",
        eve.0
    )
    .fetch_one(&mut *raw)
    .await
    .unwrap();
    let worker = service.clone();
    let refusal = tokio::spawn(async move {
        worker
            .join(eve, None, AdultAnswer::Refused, "", false, profile())
            .await
    });
    wait_for_row(&pool).await;
    let race_id = Uuid::now_v7();
    sqlx::query!("INSERT INTO taste_adult_answers (user_id, answer, answered_at) VALUES ($1, 'confirmed', clock_timestamp()) /* refusal race */", eve.0).execute(&mut *raw).await.unwrap();
    sqlx::query!("INSERT INTO taste_memberships (id, user_id, nickname, city, language, intent, humour_tags, consent_version, consented_at, introductions_enabled, paused, generation, joined_at) VALUES ($1, $2, 'n', 'c', 'en', 'open', ARRAY[]::text[], '1', clock_timestamp(), false, false, 0, clock_timestamp()) /* refusal race */", race_id, eve.0).execute(&mut *raw).await.unwrap();
    raw.commit().await.unwrap();
    assert_eq!(
        tokio::time::timeout(Duration::from_secs(5), refusal)
            .await
            .unwrap()
            .unwrap()
            .unwrap(),
        JoinOutcome::Refused
    );
    let state = sqlx::query!("SELECT a.answer, m.left_at IS NOT NULL AS \"closed!\" FROM taste_adult_answers a JOIN taste_memberships m ON m.user_id = a.user_id WHERE m.id = $1 /* refusal race result */", race_id).fetch_one(&pool).await.unwrap();
    assert_eq!((state.answer.as_str(), state.closed), ("refused", true));

    // A restored open period is closed even when refusal was already stored.
    let restored = Uuid::now_v7();
    sqlx::query!("INSERT INTO taste_memberships (id, user_id, nickname, city, language, intent, humour_tags, consent_version, consented_at, introductions_enabled, paused, generation, joined_at) VALUES ($1, $2, 'n', 'c', 'en', 'open', ARRAY[]::text[], '1', now(), false, false, 0, clock_timestamp() + interval '1 second') /* restored */", restored, eve.0).execute(&pool).await.unwrap();
    assert_eq!(
        service
            .join(eve, None, AdultAnswer::Confirmed, "1", false, profile())
            .await
            .unwrap(),
        JoinOutcome::Refused
    );
    assert!(service.membership(eve).await.unwrap().is_none());
    let frank = UserId(Uuid::now_v7());
    sqlx::query!("INSERT INTO users (id, handle, email, password_hash) VALUES ($1, 'frank', 'frank@example.test', 'hash')", frank.0).execute(&pool).await.unwrap();
    let JoinOutcome::Joined(frank_member) = service
        .join(frank, None, AdultAnswer::Confirmed, "1", false, profile())
        .await
        .unwrap()
    else {
        panic!()
    };
    let mut raw = pool.begin().await.unwrap();
    sqlx::query!(
        "SELECT id FROM users WHERE id = $1 FOR NO KEY UPDATE /* leave race */",
        frank.0
    )
    .fetch_one(&mut *raw)
    .await
    .unwrap();
    let worker = service.clone();
    let id = frank_member.id;
    let leaving = tokio::spawn(async move { worker.leave(frank, id).await });
    wait_for_row(&pool).await;
    sqlx::query!("UPDATE taste_memberships SET joined_at = clock_timestamp() + interval '1 second' WHERE id = $1 /* future leave */", frank_member.id).execute(&mut *raw).await.unwrap();
    raw.commit().await.unwrap();
    tokio::time::timeout(Duration::from_secs(5), leaving)
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    assert!(sqlx::query_scalar!("SELECT left_at >= joined_at AS \"valid!\" FROM taste_memberships WHERE id = $1 /* future leave */", frank_member.id).fetch_one(&pool).await.unwrap());

    let small = postgres::connect_matching_pool(&config).await.unwrap();
    let mut a = small.acquire().await.unwrap();
    let mut b = small.acquire().await.unwrap();
    let mut c = small.acquire().await.unwrap();
    assert!(
        tokio::time::timeout(Duration::from_secs(2), small.acquire())
            .await
            .unwrap()
            .is_err()
    );
    assert_eq!(
        sqlx::query_scalar!("SELECT 1 AS \"one!\"")
            .fetch_one(&pool)
            .await
            .unwrap(),
        1
    );
    for connection in [&mut *a, &mut *b, &mut *c] {
        let settings = sqlx::query!("SELECT current_setting('statement_timeout') AS \"statement!\", current_setting('idle_in_transaction_session_timeout') AS \"idle!\"").fetch_one(connection).await.unwrap();
        assert_eq!(
            (settings.statement.as_str(), settings.idle.as_str()),
            ("5s", "5s")
        );
    }
    drop((a, b, c));
    let mut held = pool.begin().await.unwrap();
    sqlx::query!(
        "SELECT id FROM users WHERE id = $1 FOR NO KEY UPDATE",
        carol.0
    )
    .fetch_one(&mut *held)
    .await
    .unwrap();
    let mut timed = small.begin().await.unwrap();
    let result = tokio::time::timeout(
        Duration::from_secs(7),
        sqlx::query!("UPDATE users SET handle = handle WHERE id = $1", carol.0)
            .execute(&mut *timed),
    )
    .await
    .unwrap();
    assert!(result.is_err());
    timed.rollback().await.unwrap();
    held.rollback().await.unwrap();
    assert_eq!(
        sqlx::query_scalar!("SELECT 1 AS \"one!\" /* after rollback */")
            .fetch_one(&small)
            .await
            .unwrap(),
        1
    );
    let small_service = TasteService::new(
        PgUnitOfWork::new(small.clone()),
        PgTasteRepository,
        PgConversationRepository,
        UserService::new(PgUserRepository::new(small.clone())),
        UuidV7Generator,
    );
    assert_eq!(
        small_service.membership(carol).await.unwrap(),
        service.membership(carol).await.unwrap()
    );
    assert!(matches!(
        small_service
            .join(
                dave,
                Some(dave_member.id),
                AdultAnswer::Confirmed,
                "1",
                false,
                profile()
            )
            .await
            .unwrap(),
        JoinOutcome::Joined(_)
    ));
    small.close().await;
}

async fn wait_for_row(pool: &sqlx::PgPool) {
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            let waiting = sqlx::query_scalar!("SELECT EXISTS (SELECT 1 FROM pg_lock_status() WHERE locktype = 'transactionid' AND NOT granted) AS \"waiting!\"").fetch_one(pool).await.unwrap();
            if waiting { break; }
            tokio::task::yield_now().await;
        }
    }).await.unwrap();
}

#[tokio::test]
async fn validation_and_serialized_account_changes() {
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
    let user = UserId(Uuid::now_v7());
    sqlx::query!("INSERT INTO users (id, handle, email, password_hash) VALUES ($1, 'validation', 'validation@example.test', 'hash')", user.0).execute(&pool).await.unwrap();
    let service = Arc::new(TasteService::new(
        PgUnitOfWork::new(pool.clone()),
        PgTasteRepository,
        PgConversationRepository,
        UserService::new(PgUserRepository::new(pool.clone())),
        UuidV7Generator,
    ));

    let mut invalid = Vec::new();
    let mut p = profile();
    p.nickname = " ".into();
    invalid.push(p);
    let mut p = profile();
    p.nickname = "x".repeat(31);
    invalid.push(p);
    let mut p = profile();
    p.nickname = "\nprivate".into();
    invalid.push(p);
    let mut p = profile();
    p.city = " ".into();
    invalid.push(p);
    let mut p = profile();
    p.city = "x".repeat(61);
    invalid.push(p);
    let mut p = profile();
    p.city = "private\t".into();
    invalid.push(p);
    let mut p = profile();
    p.language = "EN".into();
    invalid.push(p);
    let mut p = profile();
    p.language = "eng".into();
    invalid.push(p);
    let mut p = profile();
    p.intent = "private".into();
    invalid.push(p);
    let mut p = profile();
    p.humour_tags = vec!["dry".into(), "dry".into()];
    invalid.push(p);
    let mut p = profile();
    p.humour_tags = vec!["private".into()];
    invalid.push(p);
    let mut p = profile();
    p.humour_tags = ["dry", "dark", "puns", "niche"]
        .into_iter()
        .map(str::to_owned)
        .collect();
    invalid.push(p);
    for p in invalid {
        assert!(!format!("{p:?}").contains("private"));
        let error = service
            .join(user, None, AdultAnswer::Confirmed, "1", false, p)
            .await
            .unwrap_err();
        assert_eq!(error, TasteError::InvalidInput);
        assert!(!format!("{error} {error:?}").contains("private"));
    }
    assert_eq!(
        service
            .join(
                user,
                None,
                AdultAnswer::Confirmed,
                "private",
                false,
                profile()
            )
            .await,
        Err(TasteError::InvalidInput)
    );
    let count = sqlx::query_scalar!(
        "SELECT count(*) AS \"count!\" FROM taste_adult_answers WHERE user_id = $1",
        user.0
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(count, 0);
    let mut boundary = profile();
    boundary.nickname = "é".repeat(30);
    boundary.city = "界".repeat(60);
    boundary.intent = "friendship".into();
    boundary.humour_tags = vec!["absurd".into(), "wholesome".into(), "sarcastic".into()];
    assert!(boundary.validated().is_ok());
    let mut casual = profile();
    casual.intent = "casual_talk".into();
    casual.humour_tags.clear();
    assert!(casual.validated().is_ok());
    for text in ["नाम", "👨‍👩‍👧‍👦"] {
        let mut p = profile();
        p.nickname = text.into();
        assert!(p.validated().is_ok());
    }
    for c in [
        '\u{00ad}', '\u{061c}', '\u{180e}', '\u{200b}', '\u{200e}', '\u{200f}', '\u{202a}',
        '\u{202b}', '\u{202c}', '\u{202d}', '\u{202e}', '\u{2060}', '\u{2061}', '\u{2062}',
        '\u{2063}', '\u{2064}', '\u{2065}', '\u{2066}', '\u{2067}', '\u{2068}', '\u{2069}',
        '\u{feff}',
    ] {
        let mut p = profile();
        p.nickname = format!("a{c}b");
        assert_eq!(p.validated().unwrap_err(), TasteError::InvalidInput);
    }
    for invisible in ["‌‍", "\u{301}", "\u{fe0f}"] {
        let mut p = profile();
        p.city = invisible.into();
        assert_eq!(p.validated().unwrap_err(), TasteError::InvalidInput);
    }

    let mut gate = pool.begin().await.unwrap();
    sqlx::query!(
        "SELECT id FROM users WHERE id = $1 FOR UPDATE /* concurrent joins */",
        user.0
    )
    .fetch_one(&mut *gate)
    .await
    .unwrap();
    let one_service = service.clone();
    let one = tokio::spawn(async move {
        one_service
            .join(user, None, AdultAnswer::Confirmed, "1", false, profile())
            .await
    });
    wait_for_row(&pool).await;
    let two_service = service.clone();
    let two = tokio::spawn(async move {
        two_service
            .join(user, None, AdultAnswer::Confirmed, "1", true, profile())
            .await
    });
    gate.commit().await.unwrap();
    let (one, two) = tokio::time::timeout(Duration::from_secs(5), async {
        (one.await.unwrap().unwrap(), two.await.unwrap().unwrap())
    })
    .await
    .unwrap();
    assert_eq!(one, two);
    let JoinOutcome::Joined(member) = one else {
        panic!()
    };
    assert!(!format!("{member:?}").contains("Person"));
    assert_eq!(
        service
            .join(user, None, AdultAnswer::Confirmed, "bad", true, profile())
            .await,
        Err(TasteError::InvalidInput)
    );
    assert_eq!(
        service
            .join(user, None, AdultAnswer::Confirmed, "1", true, profile())
            .await
            .unwrap(),
        JoinOutcome::Joined(member.clone())
    );

    let mut deletion = pool.begin().await.unwrap();
    sqlx::query!("UPDATE users SET deleted_at = now(), email = NULL, password_hash = NULL, email_verified_at = NULL, handle = replace(id::text, '-', '') WHERE id = $1", user.0).execute(&mut *deletion).await.unwrap();
    let worker = service.clone();
    let joining = tokio::spawn(async move {
        worker
            .join(user, None, AdultAnswer::Confirmed, "1", false, profile())
            .await
    });
    wait_for_row(&pool).await;
    deletion.commit().await.unwrap();
    assert_eq!(
        tokio::time::timeout(Duration::from_secs(5), joining)
            .await
            .unwrap()
            .unwrap(),
        Err(TasteError::NotFound)
    );
    assert_eq!(service.membership(user).await, Err(TasteError::NotFound));
    assert_eq!(
        service.membership_overview(user).await,
        Err(TasteError::NotFound)
    );
    assert_eq!(
        service.leave(user, member.id).await,
        Err(TasteError::NotFound)
    );
}
