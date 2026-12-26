#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
#[path = "common/database.rs"]
mod database;

use relay_domain::{UserId, UuidV7Generator};
use relay_protocol::taste::{NoIntroduction, Reply};
use relay_server::{
    config::{DatabaseConfig, MatchingAccess},
    infrastructure::postgres::{
        self, PgUnitOfWork, conversations::PgConversationRepository, outbox::PgOutboxWriter,
        sync::PgSyncRepository, taste_introductions::PgIntroductionRepository,
        users::PgUserRepository,
    },
    modules::{
        conversations::{ContactStopRepository, ConversationsService},
        sync::SyncService,
        taste::{Current, IntroductionRepository, IntroductionService, ReplyOutcome, TasteError},
        uow::{EligibilityBarrier, UnitOfWork},
        users::UserService,
    },
    transport::http::state::IntroductionStatusLookup,
};
use std::{sync::Arc, time::Duration};

use uuid::Uuid;

type Service = IntroductionService<
    PgUnitOfWork,
    PgIntroductionRepository,
    PgConversationRepository,
    PgUserRepository,
    UuidV7Generator,
    PgSyncRepository,
    PgOutboxWriter,
>;

async fn setup() -> (
    database::Guard,
    sqlx::PgPool,
    [UserId; 2],
    [Uuid; 2],
    Uuid,
    Arc<Service>,
) {
    let (container, url) = database::start().await;
    let config =
        DatabaseConfig::from_env(|key| (key == "RELAY_DATABASE_URL").then(|| url.clone())).unwrap();
    let pool = postgres::connect_pool(&config).await.unwrap();
    postgres::run_migrations(&pool).await.unwrap();
    let mut people = [UserId(Uuid::now_v7()), UserId(Uuid::now_v7())];
    people.sort_unstable_by_key(|u| u.0);
    let memberships = [Uuid::now_v7(), Uuid::now_v7()];
    for (index, user) in people.iter().enumerate() {
        let handle = format!("person{index}");
        let email = format!("person{index}@example.test");
        sqlx::query!("INSERT INTO users (id, handle, email, password_hash, email_verified_at) VALUES ($1, $2, $3, 'hash', now())", user.0, handle, email).execute(&pool).await.unwrap();
        sqlx::query!("INSERT INTO taste_adult_answers (user_id, answer, answered_at) VALUES ($1, 'confirmed', now())", user.0).execute(&pool).await.unwrap();
        sqlx::query!("INSERT INTO taste_memberships (id, user_id, nickname, city, language, intent, humour_tags, consent_version, consented_at, introductions_enabled, paused, generation, joined_at) VALUES ($1, $2, 'nickname', 'city', 'en', 'open', '{}', '1', now(), true, false, 0, now())", memberships[index], user.0).execute(&pool).await.unwrap();
    }
    sqlx::query!("INSERT INTO taste_rounds (number, seed, engine_version, trial, state, fence, created_at, completed_at, closes_at) VALUES (1, 1, 'test', false, 'completed', 0, now(), now(), now() + interval '144 hours')").execute(&pool).await.unwrap();
    let introduction = Uuid::now_v7();
    sqlx::query!("INSERT INTO taste_introductions (id, round_number, user_a, user_b, membership_a, membership_b, created_at, closes_at) VALUES ($1, 1, $2, $3, $4, $5, now(), now() + interval '144 hours')", introduction, people[0].0, people[1].0, memberships[0], memberships[1]).execute(&pool).await.unwrap();
    for index in 0..2 {
        sqlx::query!("INSERT INTO taste_introduction_sides (introduction_id, round_number, membership_id, user_id, other_user_id, other_nickname) VALUES ($1, 1, $2, $3, $4, 'nickname')", introduction, memberships[index], people[index].0, people[1-index].0).execute(&pool).await.unwrap();
    }
    for position in 1_i32..=3 {
        let card = Uuid::now_v7();
        sqlx::query!("INSERT INTO taste_cards (id, position, language, description, picture_hash, rights_record, withdrawn_at) VALUES ($1, $2, 'en', 'card', '\\x00', 'test', CASE WHEN $2 = 2 THEN now() END)", card, position).execute(&pool).await.unwrap();
        sqlx::query!("INSERT INTO taste_introduction_likes (introduction_id, position, card_id) VALUES ($1, $2, $3)", introduction, position as i16, card).execute(&pool).await.unwrap();
    }
    let access = MatchingAccess::from_env(|key| match key {
        "RELAY_MATCHING" => Some("true".into()),
        "RELAY_MATCHING_OWN_ACCOUNTS" => Some(format!("{},{}", people[0].0, people[1].0)),
        _ => None,
    })
    .unwrap();
    let uow = PgUnitOfWork::new(pool.clone());
    let service = Arc::new(IntroductionService::new(
        uow.clone(),
        PgIntroductionRepository,
        PgConversationRepository,
        UserService::new(PgUserRepository::new(pool.clone())),
        ConversationsService::new(uow.clone(), PgConversationRepository, UuidV7Generator),
        SyncService::new(uow, PgSyncRepository),
        PgOutboxWriter,
        access,
    ));
    (container, pool, people, memberships, introduction, service)
}

async fn wait_for_pair_lock(pool: &sqlx::PgPool) {
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            let waiting: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM (SELECT * FROM pg_locks WHERE pid IN (SELECT pid FROM pg_stat_activity WHERE datname = current_database())) AS scoped_locks WHERE locktype = 'advisory' AND classid::bigint >> 16 = 21068 AND NOT granted)").fetch_one(pool).await.unwrap();
            if waiting { break; }
            tokio::task::yield_now().await;
        }
    }).await.unwrap();
}

#[tokio::test]
async fn views_hide_peer_state_and_reject_ineligible_matches() {
    tokio::time::timeout(Duration::from_secs(120), async {
        let (_container, pool, people, memberships, introduction, service) = setup().await;
        let Current::Introduction(first) = service.current(people[0]).await.unwrap() else { panic!() };
        let Current::Introduction(second) = service.current(people[1]).await.unwrap() else { panic!() };
        assert_eq!(first.shared, second.shared);
        assert_eq!((first.conversation, second.conversation), (None, None));
        assert_eq!(first.shared.len(), 3);
        assert_eq!(first.shared[1].position, 2);
        assert!(!service.reply(people[1], introduction, Reply::Interested).await.unwrap().matched);
        assert_eq!(service.current(people[0]).await.unwrap(), Current::Introduction(first.clone()));
        assert!(!service.reply(people[0], introduction, Reply::NotNow).await.unwrap().matched);
        sqlx::query!("UPDATE taste_memberships SET paused = true WHERE id = $1 /* own eligibility */", memberships[0]).execute(&pool).await.unwrap();
        assert_eq!(service.reply(people[0], introduction, Reply::Interested).await.unwrap(), ReplyOutcome { matched: false, conversation: None });
        sqlx::query!("UPDATE taste_memberships SET paused = false, introductions_enabled = false WHERE id = $1 /* own eligibility */", memberships[0]).execute(&pool).await.unwrap();
        assert_eq!(service.reply(people[0], introduction, Reply::Interested).await.unwrap(), ReplyOutcome { matched: false, conversation: None });
        sqlx::query!("UPDATE taste_memberships SET introductions_enabled = true WHERE id = $1 /* own eligibility */", memberships[0]).execute(&pool).await.unwrap();
        let baseline = service.current(people[0]).await.unwrap();
        sqlx::query!("UPDATE taste_memberships SET paused = true WHERE id = $1", memberships[1]).execute(&pool).await.unwrap();
        assert_eq!(service.current(people[0]).await.unwrap(), baseline);
        assert_eq!(service.reply(people[0], introduction, Reply::Interested).await.unwrap(), ReplyOutcome { matched: false, conversation: None });
        sqlx::query!("UPDATE taste_memberships SET paused = false WHERE id = $1", memberships[1]).execute(&pool).await.unwrap();
        let before_left = baseline.clone();
        sqlx::query!("UPDATE taste_memberships SET left_at = now() WHERE id = $1", memberships[1]).execute(&pool).await.unwrap();
        assert_eq!(service.reply(people[0], introduction, Reply::Interested).await.unwrap(), ReplyOutcome { matched: false, conversation: None });
        assert_eq!(service.current(people[0]).await.unwrap(), before_left);
        sqlx::query!("UPDATE taste_memberships SET left_at = NULL WHERE id = $1", memberships[1]).execute(&pool).await.unwrap();
        sqlx::query!("INSERT INTO contact_stops (from_user, to_user, reason) VALUES ($1, $2, 'block')", people[1].0, people[0].0).execute(&pool).await.unwrap();
        assert_eq!(service.current(people[0]).await.unwrap(), before_left);
        assert_eq!(service.reply(people[0], introduction, Reply::Interested).await.unwrap(), ReplyOutcome { matched: false, conversation: None });
        sqlx::query!("DELETE FROM contact_stops WHERE from_user = $1 AND to_user = $2", people[1].0, people[0].0).execute(&pool).await.unwrap();
        sqlx::query!("UPDATE taste_memberships SET introductions_enabled = false WHERE id = $1", memberships[1]).execute(&pool).await.unwrap();
        assert_eq!(service.current(people[0]).await.unwrap(), before_left);
        assert_eq!(service.reply(people[0], introduction, Reply::Interested).await.unwrap(), ReplyOutcome { matched: false, conversation: None });
        sqlx::query!("UPDATE taste_memberships SET introductions_enabled = true WHERE id = $1", memberships[1]).execute(&pool).await.unwrap();
        sqlx::query!("UPDATE users SET deleted_at = now(), email = NULL, password_hash = NULL WHERE id = $1", people[1].0).execute(&pool).await.unwrap();
        assert_eq!(service.current(people[0]).await.unwrap(), Current::Reason(NoIntroduction::NotEnoughAnswers));
        assert_eq!(service.open_introduction_id(people[0]).await.unwrap(), None);
        assert_eq!(service.reply(people[0], introduction, Reply::Interested).await, Err(TasteError::NotFound));
        let mut tx = pool.begin().await.unwrap();
        assert!(PgIntroductionRepository.peer(&mut tx, people[0], introduction).await.unwrap().is_none());
        assert!(PgIntroductionRepository.state(&mut tx, people[0], introduction).await.unwrap().is_none());
        tx.rollback().await.unwrap();
        sqlx::query!("UPDATE users SET deleted_at = NULL, email = 'restored@example.test', password_hash = 'hash' WHERE id = $1", people[1].0).execute(&pool).await.unwrap();
        sqlx::query!("DELETE FROM taste_introduction_sides WHERE introduction_id = $1 AND user_id = $2", introduction, people[1].0).execute(&pool).await.unwrap();
        assert_eq!(service.current(people[0]).await.unwrap(), before_left);
        assert_eq!(service.reply(people[0], introduction, Reply::Interested).await.unwrap(), ReplyOutcome { matched: false, conversation: None });
        sqlx::query!("INSERT INTO taste_introduction_sides (introduction_id, round_number, membership_id, user_id, other_user_id, other_nickname, reply) VALUES ($1, 1, $2, $3, $4, 'nickname', 'interested')", introduction, memberships[1], people[1].0, people[0].0).execute(&pool).await.unwrap();
        sqlx::query!("UPDATE taste_introductions SET membership_b = NULL WHERE id = $1", introduction).execute(&pool).await.unwrap();
        assert_eq!(service.reply(people[0], introduction, Reply::Interested).await.unwrap(), ReplyOutcome { matched: false, conversation: None });
        sqlx::query!("UPDATE taste_introductions SET membership_b = $2 WHERE id = $1", introduction, memberships[1]).execute(&pool).await.unwrap();
        let restricted = MatchingAccess::from_env(|key| match key {
            "RELAY_MATCHING" => Some("true".into()),
            "RELAY_MATCHING_OWN_ACCOUNTS" => Some(people[0].0.to_string()),
            _ => None,
        }).unwrap();
        let uow = PgUnitOfWork::new(pool.clone());
        let restricted_service = IntroductionService::new(uow.clone(), PgIntroductionRepository, PgConversationRepository,
            UserService::new(PgUserRepository::new(pool.clone())),
            ConversationsService::new(uow.clone(), PgConversationRepository, UuidV7Generator),
            SyncService::new(uow, PgSyncRepository), PgOutboxWriter, restricted);
        assert_eq!(restricted_service.current(people[0]).await.unwrap(), before_left);
        assert!(!restricted_service.reply(people[0], introduction, Reply::Interested).await.unwrap().matched);
        assert!(!restricted_service.reply(people[1], introduction, Reply::Interested).await.unwrap().matched);
        sqlx::query!("INSERT INTO contact_stops (from_user, to_user, reason) VALUES ($1, $2, 'block') /* reverse */", people[0].0, people[1].0).execute(&pool).await.unwrap();
        assert_eq!(service.current(people[0]).await.unwrap(), before_left);
        assert_eq!(service.reply(people[0], introduction, Reply::Interested).await.unwrap(), ReplyOutcome { matched: false, conversation: None });
        sqlx::query!("DELETE FROM contact_stops WHERE from_user = $1 AND to_user = $2 /* reverse */", people[0].0, people[1].0).execute(&pool).await.unwrap();
        sqlx::query!("UPDATE taste_memberships SET left_at = now() WHERE id = $1 /* rejoin */", memberships[1]).execute(&pool).await.unwrap();
        let new_membership = Uuid::now_v7();
        sqlx::query!("INSERT INTO taste_memberships (id, user_id, nickname, city, language, intent, humour_tags, consent_version, consented_at, introductions_enabled, paused, generation, joined_at) VALUES ($1, $2, 'nickname', 'city', 'en', 'open', '{}', '1', now(), true, false, 0, now()) /* rejoin */", new_membership, people[1].0).execute(&pool).await.unwrap();
        assert_eq!(service.current(people[0]).await.unwrap(), before_left);
        assert_eq!(service.reply(people[0], introduction, Reply::Interested).await.unwrap(), ReplyOutcome { matched: false, conversation: None });
        sqlx::query!("UPDATE users SET deleted_at = now(), email = NULL, password_hash = NULL WHERE id = $1 /* caller */", people[0].0).execute(&pool).await.unwrap();
        assert_eq!(service.reply(people[0], introduction, Reply::Interested).await, Err(TasteError::NotFound));
    }).await.unwrap();
}

#[tokio::test]
async fn reply_waits_for_stop_leave_and_expiry() {
    tokio::time::timeout(Duration::from_secs(120), async {
        let (_container, pool, people, memberships, introduction, service) = setup().await;
        service.reply(people[1], introduction, Reply::Interested).await.unwrap();
        let uow = PgUnitOfWork::new(pool.clone());
        let mut tx = uow.begin().await.unwrap();
        PgConversationRepository.lock_shared(&mut tx).await.unwrap();
        PgConversationRepository.lock_pair(&mut tx, people[0], people[1]).await.unwrap();
        sqlx::query!("INSERT INTO contact_stops (from_user, to_user, reason) VALUES ($1, $2, 'ended')", people[1].0, people[0].0).execute(&mut *tx).await.unwrap();
        let pending = { let service = service.clone(); tokio::spawn(async move { service.reply(people[0], introduction, Reply::Interested).await }) };
        wait_for_pair_lock(&pool).await;
        uow.commit(tx).await.unwrap();
        assert!(!pending.await.unwrap().unwrap().matched);
        sqlx::query!("DELETE FROM contact_stops WHERE from_user = $1 AND to_user = $2 AND reason = 'ended'", people[1].0, people[0].0).execute(&pool).await.unwrap();
        let mut tx = uow.begin().await.unwrap();
        PgConversationRepository.lock_shared(&mut tx).await.unwrap();
        PgConversationRepository.lock_pair(&mut tx, people[0], people[1]).await.unwrap();
        sqlx::query!("UPDATE taste_memberships SET left_at = now() WHERE id = $1 /* race */", memberships[1]).execute(&mut *tx).await.unwrap();
        let pending = { let service = service.clone(); tokio::spawn(async move { service.reply(people[0], introduction, Reply::Interested).await }) };
        wait_for_pair_lock(&pool).await;
        uow.commit(tx).await.unwrap();
        assert!(!pending.await.unwrap().unwrap().matched);
        sqlx::query!("UPDATE taste_memberships SET left_at = NULL WHERE id = $1 /* race */", memberships[1]).execute(&pool).await.unwrap();
        let mut tx = uow.begin().await.unwrap();
        PgConversationRepository.lock_shared(&mut tx).await.unwrap();
        PgConversationRepository.lock_pair(&mut tx, people[0], people[1]).await.unwrap();
        sqlx::query!("UPDATE taste_introductions SET created_at = now() - interval '145 hours', closes_at = now() - interval '1 hour' WHERE id = $1", introduction).execute(&mut *tx).await.unwrap();
        let pending = { let service = service.clone(); tokio::spawn(async move { service.reply(people[0], introduction, Reply::Interested).await }) };
        wait_for_pair_lock(&pool).await;
        uow.commit(tx).await.unwrap();
        assert_eq!(pending.await.unwrap(), Err(TasteError::NotFound));
        assert_eq!(service.current(people[0]).await.unwrap(), Current::Reason(NoIntroduction::NotEnoughAnswers));
        sqlx::query!("UPDATE taste_memberships SET paused = true WHERE id = $1 /* own */", memberships[0]).execute(&pool).await.unwrap();
        assert_eq!(service.current(people[0]).await.unwrap(), Current::Reason(NoIntroduction::SwitchedOff));
        sqlx::query!("UPDATE taste_memberships SET paused = false WHERE id = $1 /* own */", memberships[0]).execute(&pool).await.unwrap();
        sqlx::query!("UPDATE taste_introductions SET created_at = now(), closes_at = now() + interval '144 hours' WHERE id = $1", introduction).execute(&pool).await.unwrap();
        sqlx::query!("UPDATE taste_memberships SET left_at = now() WHERE id = $1 /* own */", memberships[0]).execute(&pool).await.unwrap();
        assert_eq!(service.reply(people[0], introduction, Reply::Interested).await, Err(TasteError::NotFound));
        sqlx::query!("UPDATE taste_memberships SET left_at = NULL WHERE id = $1 /* own */", memberships[0]).execute(&pool).await.unwrap();
    }).await.unwrap();
}

#[tokio::test]
async fn replies_persist_and_concurrent_match_is_atomic() {
    tokio::time::timeout(Duration::from_secs(120), async {
        let (_container, pool, people, _memberships, introduction, service) = setup().await;
        assert_eq!(service.reply(people[0], introduction, Reply::NotNow).await.unwrap(), ReplyOutcome { matched: false, conversation: None });
        let Current::Introduction(seen) = service.current(people[0]).await.unwrap() else { panic!() };
        assert_eq!(seen.reply, Some(Reply::NotNow));
        assert_eq!(service.reply(people[0], introduction, Reply::Interested).await.unwrap(), ReplyOutcome { matched: false, conversation: None });
        let Current::Introduction(seen) = service.current(people[0]).await.unwrap() else { panic!() };
        assert_eq!(seen.reply, Some(Reply::Interested));
        let mut tasks = tokio::task::JoinSet::new();
        for index in 0..100 {
            let service = service.clone();
            let user = people[index % 2];
            tasks.spawn(async move { service.reply(user, introduction, Reply::Interested).await.unwrap() });
        }
        let mut found = None;
        while let Some(outcome) = tasks.join_next().await {
            let outcome = outcome.unwrap();
            assert_eq!(outcome.matched, outcome.conversation.is_some());
            if let Some(chat) = outcome.conversation {
                assert!(outcome.matched);
                assert!(found.is_none() || found == Some(chat));
                found = Some(chat);
            }
        }
        let chat = found.unwrap();
        for person in people {
            let Current::Introduction(seen) = service.current(person).await.unwrap() else { panic!() };
            assert_eq!(seen.conversation, Some(chat));
        }
        let changed = service.reply(people[0], introduction, Reply::NotNow).await.unwrap();
        assert_eq!(changed, ReplyOutcome { matched: true, conversation: Some(chat) });
        let Current::Introduction(after_change) = service.current(people[0]).await.unwrap() else { panic!() };
        assert_eq!(after_change.reply, Some(Reply::Interested));
        assert_eq!(service.reply(people[0], introduction, Reply::Interested).await.unwrap(), changed);
        let Current::Introduction(seen) = service.current(people[0]).await.unwrap() else { panic!() };
        assert_eq!(seen.reply, Some(Reply::Interested));
        assert_eq!(sqlx::query_scalar!("SELECT count(*) AS \"count!\" FROM outbox_events /* match wakes */").fetch_one(&pool).await.unwrap(), 2);
        assert_eq!(sqlx::query_scalar!("SELECT count(*) AS \"count!\" FROM taste_matches").fetch_one(&pool).await.unwrap(), 1);
        assert_eq!(sqlx::query_scalar!("SELECT count(*) AS \"count!\" FROM conversations").fetch_one(&pool).await.unwrap(), 1);
        assert_eq!(sqlx::query_scalar!("SELECT count(*) AS \"count!\" FROM user_events WHERE event_type = 'conversation.created'").fetch_one(&pool).await.unwrap(), 2);
        sqlx::query!("DELETE FROM taste_matches WHERE user_a = $1 AND user_b = $2", people[0].0, people[1].0).execute(&pool).await.unwrap();
        sqlx::query!("DELETE FROM user_events WHERE conversation_id = $1", chat.0).execute(&pool).await.unwrap();
        sqlx::query!("DELETE FROM outbox_events").execute(&pool).await.unwrap();
        sqlx::query!("DELETE FROM conversation_members WHERE conversation_id = $1", chat.0).execute(&pool).await.unwrap();
        sqlx::query!("DELETE FROM conversation_counters WHERE conversation_id = $1", chat.0).execute(&pool).await.unwrap();
        sqlx::query!("DELETE FROM conversations WHERE id = $1", chat.0).execute(&pool).await.unwrap();
        let ordinary = ConversationsService::new(PgUnitOfWork::new(pool.clone()), PgConversationRepository, UuidV7Generator);
        let (manual, created) = ordinary.open_direct(people[0], people[1], &UserService::new(PgUserRepository::new(pool.clone()))).await.unwrap();
        assert!(created);
        sqlx::query!("UPDATE taste_introduction_sides SET reply = NULL WHERE introduction_id = $1 /* reuse */", introduction).execute(&pool).await.unwrap();
        assert!(!service.reply(people[0], introduction, Reply::Interested).await.unwrap().matched);
        assert_eq!(service.reply(people[1], introduction, Reply::Interested).await.unwrap().conversation, Some(manual.id));
        assert_eq!(sqlx::query_scalar!("SELECT count(*) AS \"count!\" FROM user_events WHERE event_type = 'conversation.created' /* reuse */").fetch_one(&pool).await.unwrap(), 0);
        assert_eq!(sqlx::query_scalar!("SELECT count(*) AS \"count!\" FROM outbox_events /* reuse */").fetch_one(&pool).await.unwrap(), 0);
    }).await.unwrap();
}
