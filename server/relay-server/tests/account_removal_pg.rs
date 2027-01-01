#![allow(clippy::unwrap_used, clippy::expect_used)]
#[path = "common/database.rs"]
mod database;

mod common;

use relay_domain::UserId;
use relay_server::{
    config::DatabaseConfig,
    infrastructure::postgres::{
        self, outbox::PgOutboxWriter, sync::PgSyncRepository, users::PgUserRepository,
    },
    modules::deletion::remove_events_in,
};
use sqlx::Row;

use uuid::Uuid;

#[tokio::test]
async fn event_removal_is_bounded_repeatable_and_isolated() {
    let (_container, url) = database::start().await;
    let config =
        DatabaseConfig::from_env(|key| (key == "RELAY_DATABASE_URL").then(|| url.clone())).unwrap();
    let pool = postgres::connect_pool(&config).await.unwrap();
    postgres::run_migrations(&pool).await.unwrap();
    let user = UserId(Uuid::now_v7());
    let peer = UserId(Uuid::now_v7());
    for (id, handle) in [(user, "alice"), (peer, "bobby")] {
        sqlx::query(
            "INSERT INTO users (id, handle, email, password_hash) VALUES ($1, $2, $3, 'hash')",
        )
        .bind(id.0)
        .bind(handle)
        .bind(format!("{handle}@example.com"))
        .execute(&pool)
        .await
        .unwrap();
        sqlx::query("INSERT INTO user_event_counters (user_id, last_event_seq) VALUES ($1, 3)")
            .bind(id.0)
            .execute(&pool)
            .await
            .unwrap();
        for seq in 1_i64..=3 {
            sqlx::query("INSERT INTO user_events (user_id, event_seq, event_type) VALUES ($1, $2, 'message.new')").bind(id.0).bind(seq).execute(&pool).await.unwrap();
            sqlx::query("INSERT INTO outbox_events (topic, user_id, payload, dead, published_at) VALUES ('wake', $1, '{}', $2, CASE WHEN $3 THEN now() ELSE NULL END)").bind(id.0).bind(seq == 2).bind(seq == 3).execute(&pool).await.unwrap();
        }
    }
    common::delete_user(&pool, user).await.unwrap();
    let users = PgUserRepository::new(pool.clone());
    let sync = PgSyncRepository;
    let outbox = PgOutboxWriter;
    let deadlocks = common::races::deadlock_count(&pool).await;
    let mut held = pool.begin().await.unwrap();
    sqlx::query("SELECT id FROM outbox_events WHERE user_id = $1 ORDER BY id LIMIT 1 FOR UPDATE")
        .bind(user.0)
        .fetch_one(&mut *held)
        .await
        .unwrap();
    let mut tx = pool.begin().await.unwrap();
    assert!(
        remove_events_in(&mut tx, user, 10, &users, &sync, &outbox)
            .await
            .unwrap()
    );
    tx.rollback().await.unwrap();
    sqlx::query("UPDATE outbox_events SET published_at = now() WHERE id = (SELECT id FROM outbox_events WHERE user_id = $1 ORDER BY id LIMIT 1)")
        .bind(user.0).execute(&mut *held).await.unwrap();
    held.commit().await.unwrap();
    assert_eq!(common::races::deadlock_count(&pool).await, deadlocks);
    let mut tx = pool.begin().await.unwrap();
    assert!(
        remove_events_in(&mut tx, user, 1, &users, &sync, &outbox)
            .await
            .unwrap()
    );
    tx.rollback().await.unwrap();
    let retained: i64 = sqlx::query_scalar("SELECT count(*) FROM user_events WHERE user_id = $1")
        .bind(user.0)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(retained, 3);
    for expected in [true, true, false, false] {
        let mut tx = pool.begin().await.unwrap();
        assert_eq!(
            remove_events_in(&mut tx, user, 1, &users, &sync, &outbox)
                .await
                .unwrap(),
            expected
        );
        tx.commit().await.unwrap();
    }
    let removed: i64 = sqlx::query_scalar("SELECT (SELECT count(*) FROM user_events WHERE user_id = $1) + (SELECT count(*) FROM outbox_events WHERE user_id = $1) + (SELECT count(*) FROM user_event_counters WHERE user_id = $1)")
        .bind(user.0).fetch_one(&pool).await.unwrap();
    assert_eq!(removed, 0);
    let row = sqlx::query("SELECT (SELECT count(*) FROM user_events WHERE user_id = $1) AS events, (SELECT count(*) FROM outbox_events WHERE user_id = $1) AS wakes, (SELECT count(*) FROM user_event_counters WHERE user_id = $1) AS counters")
        .bind(peer.0).fetch_one(&pool).await.unwrap();
    assert_eq!(
        (
            row.get::<i64, _>("events"),
            row.get::<i64, _>("wakes"),
            row.get::<i64, _>("counters")
        ),
        (3, 3, 1)
    );
}

#[tokio::test]
async fn access_removal_refuses_live_and_claimed_accounts_and_is_repeatable() {
    use relay_server::{
        infrastructure::postgres::{
            auth::PgSessionRepository, devices::PgDeviceRepository, messaging::PgMessageRepository,
            push_attempts::PgRemovalPushAttempts,
        },
        modules::deletion::{CleanupError, remove_access_in},
    };
    use time::{Duration, OffsetDateTime};

    let (_container, url) = database::start().await;
    let config =
        DatabaseConfig::from_env(|key| (key == "RELAY_DATABASE_URL").then(|| url.clone())).unwrap();
    let pool = postgres::connect_pool(&config).await.unwrap();
    postgres::run_migrations(&pool).await.unwrap();
    let user = UserId(Uuid::now_v7());
    let device = Uuid::now_v7();
    let attempt = Uuid::now_v7();
    let now = OffsetDateTime::now_utc();
    sqlx::query("INSERT INTO users (id, handle, email, password_hash) VALUES ($1, 'alice', 'alice@example.com', 'hash')").bind(user.0).execute(&pool).await.unwrap();
    sqlx::query("INSERT INTO devices (id, user_id, platform) VALUES ($1, $2, 'ios')")
        .bind(device)
        .bind(user.0)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO sessions (id, device_id, family_id, refresh_token_hash, expires_at) VALUES ($1, $2, $3, $4, $5)").bind(Uuid::now_v7()).bind(device).bind(Uuid::now_v7()).bind(vec![1_u8]).bind(now + Duration::days(1)).execute(&pool).await.unwrap();
    let users = PgUserRepository::new(pool.clone());
    let devices = PgDeviceRepository::new(pool.clone());
    let sessions = PgSessionRepository::new(pool.clone());
    let messages = PgMessageRepository;
    let push = PgRemovalPushAttempts;
    let mut tx = pool.begin().await.unwrap();
    assert_eq!(
        remove_access_in(
            &mut tx, user, now, &users, &devices, &sessions, &messages, &push
        )
        .await,
        Err(CleanupError::AuthorNotDeleted)
    );
    tx.rollback().await.unwrap();
    common::delete_user(&pool, user).await.unwrap();
    let chat = Uuid::now_v7();
    sqlx::query("INSERT INTO conversations (id, kind, direct_key) VALUES ($1, 'direct', $2)")
        .bind(chat)
        .bind(chat.to_string())
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO messages (id, conversation_id, sequence_number, sender_id, sender_device_id, client_message_id, content_type) VALUES ($1, $2, 1, $3, $4, $5, 'text/plain')")
        .bind(Uuid::now_v7()).bind(chat).bind(user.0).bind(device).bind(Uuid::now_v7()).execute(&pool).await.unwrap();
    let mut tx = pool.begin().await.unwrap();
    assert_eq!(
        remove_access_in(
            &mut tx, user, now, &users, &devices, &sessions, &messages, &push
        )
        .await,
        Err(CleanupError::MessagesLeft)
    );
    tx.rollback().await.unwrap();
    sqlx::query(
        "UPDATE messages SET parked_at = now(), sender_device_id = NULL WHERE sender_id = $1",
    )
    .bind(user.0)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query("INSERT INTO push_attempts (id, user_id, device_id, push_generation, kind, conversation_id, event_seq, message_seq, state, claim_until, expires_at) VALUES ($1, $2, $3, 0, 'message', $4, 1, 1, 'sending', $5, $5)")
        .bind(attempt).bind(user.0).bind(device).bind(Uuid::now_v7()).bind(now + Duration::hours(1)).execute(&pool).await.unwrap();
    let mut tx = pool.begin().await.unwrap();
    assert_eq!(
        remove_access_in(
            &mut tx, user, now, &users, &devices, &sessions, &messages, &push
        )
        .await,
        Err(CleanupError::PushStillRunning)
    );
    tx.rollback().await.unwrap();
    let count: i64 = sqlx::query_scalar("SELECT (SELECT count(*) FROM devices WHERE user_id = $1) + (SELECT count(*) FROM push_attempts WHERE user_id = $1) + (SELECT count(*) FROM sessions WHERE device_id = $2)")
        .bind(user.0).bind(device).fetch_one(&pool).await.unwrap();
    assert_eq!(count, 3);
    let mut tx = pool.begin().await.unwrap();
    assert!(
        !remove_access_in(
            &mut tx,
            user,
            now + Duration::hours(2),
            &users,
            &devices,
            &sessions,
            &messages,
            &push
        )
        .await
        .unwrap()
    );
    tx.rollback().await.unwrap();
    let count: i64 = sqlx::query_scalar("SELECT (SELECT count(*) FROM devices WHERE user_id = $1) + (SELECT count(*) FROM push_attempts WHERE user_id = $1) + (SELECT count(*) FROM sessions WHERE device_id = $2)")
        .bind(user.0).bind(device).fetch_one(&pool).await.unwrap();
    assert_eq!(count, 3);
    sqlx::query("CREATE FUNCTION fail_device_removal() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN RAISE EXCEPTION 'injected failure'; END $$").execute(&pool).await.unwrap();
    sqlx::query("CREATE TRIGGER fail_device_removal BEFORE DELETE ON devices FOR EACH ROW EXECUTE FUNCTION fail_device_removal()").execute(&pool).await.unwrap();
    let mut tx = pool.begin().await.unwrap();
    assert!(
        remove_access_in(
            &mut tx,
            user,
            now + Duration::hours(2),
            &users,
            &devices,
            &sessions,
            &messages,
            &push
        )
        .await
        .is_err()
    );
    tx.rollback().await.unwrap();
    let count: i64 = sqlx::query_scalar("SELECT (SELECT count(*) FROM devices WHERE user_id = $1) + (SELECT count(*) FROM push_attempts WHERE user_id = $1) + (SELECT count(*) FROM sessions WHERE device_id = $2)")
        .bind(user.0).bind(device).fetch_one(&pool).await.unwrap();
    assert_eq!(count, 3);
    sqlx::query("DROP TRIGGER fail_device_removal ON devices")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO sessions (id, device_id, family_id, refresh_token_hash, expires_at) SELECT gen_random_uuid(), $1, gen_random_uuid(), convert_to(n::text, 'UTF8'), $2 FROM generate_series(1, 256) n")
        .bind(device).bind(now + Duration::days(1)).execute(&pool).await.unwrap();
    // Links cross the 256-row boundary in both directions.
    let ids: Vec<Uuid> =
        sqlx::query_scalar("SELECT id FROM sessions WHERE device_id = $1 ORDER BY id")
            .bind(device)
            .fetch_all(&pool)
            .await
            .unwrap();
    sqlx::query("UPDATE sessions SET successor_id = $2 WHERE id = $1")
        .bind(ids[0])
        .bind(ids[256])
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("UPDATE sessions SET successor_id = $2 WHERE id = $1")
        .bind(ids[256])
        .bind(ids[1])
        .execute(&pool)
        .await
        .unwrap();
    let mut tx = pool.begin().await.unwrap();
    assert!(
        remove_access_in(
            &mut tx,
            user,
            now + Duration::hours(2),
            &users,
            &devices,
            &sessions,
            &messages,
            &push
        )
        .await
        .unwrap()
    );
    tx.commit().await.unwrap();
    let left: i64 = sqlx::query_scalar("SELECT count(*) FROM sessions WHERE device_id = $1")
        .bind(device)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(left, 1);
    let link: Option<Uuid> = sqlx::query_scalar("SELECT successor_id FROM sessions WHERE id = $1")
        .bind(ids[256])
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(link, None);
    for _ in 0..2 {
        let mut tx = pool.begin().await.unwrap();
        assert!(
            !remove_access_in(
                &mut tx,
                user,
                now + Duration::hours(2),
                &users,
                &devices,
                &sessions,
                &messages,
                &push
            )
            .await
            .unwrap()
        );
        tx.commit().await.unwrap();
    }
    let mut tx = pool.begin().await.unwrap();
    let remaining = relay_server::modules::deletion::nothing_left(
        &mut tx,
        user,
        &messages,
        &postgres::conversations::PgConversationRepository,
        &postgres::email_codes::PgEmailCodeRepository::new(pool.clone()),
        &devices,
        &push,
        &postgres::sync::PgSyncRepository,
        &postgres::outbox::PgOutboxWriter,
    )
    .await
    .unwrap();
    assert_eq!(
        remaining,
        relay_server::modules::deletion::Remaining::default()
    );
    tx.rollback().await.unwrap();
}

#[tokio::test]
async fn full_removal_preserves_the_peer() {
    use relay_domain::ConversationId;
    use relay_server::{
        infrastructure::postgres::{
            PgUnitOfWork, auth::PgSessionRepository, conversations::PgConversationRepository,
            devices::PgDeviceRepository, email_codes::PgEmailCodeRepository,
            messaging::PgMessageRepository, push_attempts::PgRemovalPushAttempts,
        },
        modules::deletion::{ChatCleanupService, Remaining, nothing_left, remove_access_in},
    };
    use time::{Duration, OffsetDateTime};
    let (_container, url) = database::start().await;
    let config =
        DatabaseConfig::from_env(|key| (key == "RELAY_DATABASE_URL").then(|| url.clone())).unwrap();
    let pool = postgres::connect_pool(&config).await.unwrap();
    postgres::run_migrations(&pool).await.unwrap();
    let user = UserId(Uuid::now_v7());
    let peer = UserId(Uuid::now_v7());
    let device = Uuid::now_v7();
    let peer_device = Uuid::now_v7();
    let chat = ConversationId(Uuid::now_v7());
    let now = OffsetDateTime::now_utc();
    for (id, d, name) in [(user, device, "alice"), (peer, peer_device, "bobby")] {
        sqlx::query("INSERT INTO users (id,handle,email,password_hash) VALUES ($1,$2,$3,'hash')")
            .bind(id.0)
            .bind(name)
            .bind(format!("{name}@example.com"))
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("INSERT INTO devices (id,user_id,platform) VALUES ($1,$2,'ios')")
            .bind(d)
            .bind(id.0)
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("INSERT INTO sessions (id,device_id,family_id,refresh_token_hash,expires_at) VALUES ($1,$2,$3,$4,$5)").bind(Uuid::now_v7()).bind(d).bind(Uuid::now_v7()).bind(id.0.as_bytes().to_vec()).bind(now + Duration::days(1)).execute(&pool).await.unwrap();
        sqlx::query("INSERT INTO user_event_counters (user_id,last_event_seq) VALUES ($1,3)")
            .bind(id.0)
            .execute(&pool)
            .await
            .unwrap();
        for seq in 1_i64..=3 {
            sqlx::query("INSERT INTO user_events (user_id,event_seq,event_type) VALUES ($1,$2,'message.new')").bind(id.0).bind(seq).execute(&pool).await.unwrap();
            sqlx::query("INSERT INTO outbox_events (topic,user_id,payload,dead,published_at) VALUES ('wake',$1,'{}',$2,CASE WHEN $3 THEN now() ELSE NULL END)").bind(id.0).bind(seq == 2).bind(seq == 3).execute(&pool).await.unwrap();
        }
    }
    sqlx::query("INSERT INTO conversations (id,kind,direct_key) VALUES ($1,'direct',$2)")
        .bind(chat.0)
        .bind(chat.0.to_string())
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO conversation_counters (conversation_id,last_sequence) VALUES ($1,2)")
        .bind(chat.0)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO conversation_members (conversation_id,user_id) VALUES ($1,$2),($1,$3)",
    )
    .bind(chat.0)
    .bind(user.0)
    .bind(peer.0)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query("UPDATE conversation_members SET last_read_sequence=1 WHERE conversation_id=$1 AND user_id=$2").bind(chat.0).bind(peer.0).execute(&pool).await.unwrap();
    for (seq, id, d) in [(1_i64, user, device), (2, peer, peer_device)] {
        sqlx::query("INSERT INTO messages (id,conversation_id,sequence_number,sender_id,sender_device_id,client_message_id,content_type,body) VALUES ($1,$2,$3,$4,$5,$6,'text/plain',$7)")
            .bind(Uuid::now_v7()).bind(chat.0).bind(seq).bind(id.0).bind(d).bind(Uuid::now_v7()).bind(b"message".to_vec()).execute(&pool).await.unwrap();
    }
    sqlx::query("INSERT INTO email_codes (id,user_id,purpose,code_hash,expires_at) VALUES ($1,$2,'verify_email','hash',$3)").bind(Uuid::now_v7()).bind(user.0).bind(now + Duration::days(1)).execute(&pool).await.unwrap();
    sqlx::query("INSERT INTO push_attempts (id,user_id,device_id,push_generation,kind,conversation_id,event_seq,message_seq,expires_at) VALUES ($1,$2,$3,0,'message',$4,1,1,$5)")
        .bind(Uuid::now_v7()).bind(user.0).bind(device).bind(chat.0).bind(now + Duration::days(1)).execute(&pool).await.unwrap();
    common::delete_user(&pool, user).await.unwrap();
    let users = PgUserRepository::new(pool.clone());
    let devices = PgDeviceRepository::new(pool.clone());
    let sessions = PgSessionRepository::new(pool.clone());
    let codes = PgEmailCodeRepository::new(pool.clone());
    let messages = PgMessageRepository;
    let conversations = PgConversationRepository;
    let sync = PgSyncRepository;
    let outbox = PgOutboxWriter;
    let push = PgRemovalPushAttempts;
    let mut tx = pool.begin().await.unwrap();
    let before = nothing_left(
        &mut tx,
        user,
        &messages,
        &conversations,
        &codes,
        &devices,
        &push,
        &sync,
        &outbox,
    )
    .await
    .unwrap();
    assert_eq!(
        before,
        Remaining {
            messages: true,
            chats_without_notice: true,
            sessions: true,
            devices: true,
            push_attempts: true,
            email_codes_and_tokens: true,
            events: true,
            counter: true,
            outbox: true
        }
    );
    tx.rollback().await.unwrap();
    let cleanup = ChatCleanupService::new(
        PgUnitOfWork::new(pool.clone()),
        conversations,
        messages,
        users.clone(),
        sync,
        outbox,
    );
    assert!(!cleanup.clean_chat(user, chat, 1).await.unwrap());
    assert!(!cleanup.clean_chat(user, chat, 1).await.unwrap());
    let mut tx = pool.begin().await.unwrap();
    assert_eq!(
        nothing_left(
            &mut tx,
            user,
            &messages,
            &conversations,
            &codes,
            &devices,
            &push,
            &sync,
            &outbox
        )
        .await
        .unwrap(),
        Remaining {
            messages: false,
            chats_without_notice: false,
            sessions: true,
            devices: true,
            push_attempts: true,
            email_codes_and_tokens: true,
            events: true,
            counter: true,
            outbox: true
        }
    );
    tx.rollback().await.unwrap();
    let peer_before: serde_json::Value = sqlx::query_scalar("SELECT jsonb_build_object('events',(SELECT jsonb_agg(to_jsonb(e) ORDER BY e.event_seq) FROM user_events e WHERE user_id=$1),'counter',(SELECT to_jsonb(c) FROM user_event_counters c WHERE user_id=$1),'wakes',(SELECT jsonb_agg(to_jsonb(o) ORDER BY o.id) FROM outbox_events o WHERE user_id=$1),'device',(SELECT to_jsonb(d) FROM devices d WHERE user_id=$1),'sessions',(SELECT jsonb_agg(to_jsonb(s) ORDER BY s.id) FROM sessions s JOIN devices d ON d.id=s.device_id WHERE d.user_id=$1),'messages',(SELECT jsonb_agg(to_jsonb(m) ORDER BY m.id) FROM messages m WHERE sender_id=$1))")
        .bind(peer.0).fetch_one(&pool).await.unwrap();
    let mut tx = pool.begin().await.unwrap();
    assert!(
        !remove_access_in(
            &mut tx, user, now, &users, &devices, &sessions, &messages, &push
        )
        .await
        .unwrap()
    );
    tx.commit().await.unwrap();
    let mut tx = pool.begin().await.unwrap();
    assert!(
        !remove_access_in(
            &mut tx, user, now, &users, &devices, &sessions, &messages, &push
        )
        .await
        .unwrap()
    );
    tx.commit().await.unwrap();
    let mut tx = pool.begin().await.unwrap();
    assert_eq!(
        nothing_left(
            &mut tx,
            user,
            &messages,
            &conversations,
            &codes,
            &devices,
            &push,
            &sync,
            &outbox
        )
        .await
        .unwrap(),
        Remaining {
            messages: false,
            chats_without_notice: false,
            sessions: false,
            devices: false,
            push_attempts: false,
            email_codes_and_tokens: true,
            events: true,
            counter: true,
            outbox: true
        }
    );
    tx.rollback().await.unwrap();
    sqlx::query("DELETE FROM email_codes WHERE user_id=$1")
        .bind(user.0)
        .execute(&pool)
        .await
        .unwrap();
    for expected in [true, true, false, false] {
        let mut tx = pool.begin().await.unwrap();
        assert_eq!(
            remove_events_in(&mut tx, user, 1, &users, &sync, &outbox)
                .await
                .unwrap(),
            expected
        );
        tx.commit().await.unwrap();
    }
    let mut tx = pool.begin().await.unwrap();
    assert_eq!(
        nothing_left(
            &mut tx,
            user,
            &messages,
            &conversations,
            &codes,
            &devices,
            &push,
            &sync,
            &outbox
        )
        .await
        .unwrap(),
        Remaining::default()
    );
    tx.rollback().await.unwrap();
    let peer_after: serde_json::Value = sqlx::query_scalar("SELECT jsonb_build_object('events',(SELECT jsonb_agg(to_jsonb(e) ORDER BY e.event_seq) FROM user_events e WHERE user_id=$1),'counter',(SELECT to_jsonb(c) FROM user_event_counters c WHERE user_id=$1),'wakes',(SELECT jsonb_agg(to_jsonb(o) ORDER BY o.id) FROM outbox_events o WHERE user_id=$1),'device',(SELECT to_jsonb(d) FROM devices d WHERE user_id=$1),'sessions',(SELECT jsonb_agg(to_jsonb(s) ORDER BY s.id) FROM sessions s JOIN devices d ON d.id=s.device_id WHERE d.user_id=$1),'messages',(SELECT jsonb_agg(to_jsonb(m) ORDER BY m.id) FROM messages m WHERE sender_id=$1))")
        .bind(peer.0).fetch_one(&pool).await.unwrap();
    assert_eq!(peer_before, peer_after);
}

#[tokio::test]
async fn outbox_claim_and_removal_complete_in_either_order() {
    use relay_server::infrastructure::{outbox::OutboxStore, postgres::outbox::PgOutboxStore};
    let (_container, url) = database::start().await;
    let config =
        DatabaseConfig::from_env(|key| (key == "RELAY_DATABASE_URL").then(|| url.clone())).unwrap();
    let pool = postgres::connect_pool(&config).await.unwrap();
    postgres::run_migrations(&pool).await.unwrap();
    let deadlocks = common::races::deadlock_count(&pool).await;
    for worker_first in [true, false] {
        let user = UserId(Uuid::now_v7());
        let name = format!("u{}", &user.0.simple().to_string()[1..]);
        sqlx::query("INSERT INTO users (id,handle,email,password_hash) VALUES ($1,$2,$3,'hash')")
            .bind(user.0)
            .bind(&name)
            .bind(format!("{name}@example.com"))
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("INSERT INTO user_event_counters (user_id,last_event_seq) VALUES ($1,1)")
            .bind(user.0)
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query(
            "INSERT INTO user_events (user_id,event_seq,event_type) VALUES ($1,1,'message.new')",
        )
        .bind(user.0)
        .execute(&pool)
        .await
        .unwrap();
        sqlx::query("INSERT INTO outbox_events (topic,user_id,payload) VALUES ('wake',$1,'{\"event_head\":1}')").bind(user.0).execute(&pool).await.unwrap();
        common::delete_user(&pool, user).await.unwrap();
        let users = PgUserRepository::new(pool.clone());
        let mut worker = PgOutboxStore::new(pool.clone());
        if worker_first {
            let rows = worker.claim_batch(1).await.unwrap();
            assert_eq!(rows.len(), 1);
            let mut tx = pool.begin().await.unwrap();
            assert!(
                remove_events_in(
                    &mut tx,
                    user,
                    10,
                    &users,
                    &PgSyncRepository,
                    &PgOutboxWriter
                )
                .await
                .unwrap()
            );
            tx.commit().await.unwrap();
            worker.mark_published(&[rows[0].id]).await.unwrap();
        } else {
            let mut tx = pool.begin().await.unwrap();
            assert!(
                !remove_events_in(
                    &mut tx,
                    user,
                    10,
                    &users,
                    &PgSyncRepository,
                    &PgOutboxWriter
                )
                .await
                .unwrap()
            );
            assert!(worker.claim_batch(1).await.unwrap().is_empty());
            tx.commit().await.unwrap();
        }
        let mut tx = pool.begin().await.unwrap();
        assert!(
            !remove_events_in(
                &mut tx,
                user,
                10,
                &users,
                &PgSyncRepository,
                &PgOutboxWriter
            )
            .await
            .unwrap()
        );
        tx.commit().await.unwrap();
        let left: i64 = sqlx::query_scalar("SELECT (SELECT count(*) FROM user_events WHERE user_id=$1)+(SELECT count(*) FROM user_event_counters WHERE user_id=$1)+(SELECT count(*) FROM outbox_events WHERE user_id=$1)").bind(user.0).fetch_one(&pool).await.unwrap();
        assert_eq!(left, 0);
    }
    assert_eq!(common::races::deadlock_count(&pool).await, deadlocks);
}

/// Catches: a push handover that waits in a circle with the account removal or the retention
/// clean-up, a job that one of them loses or revives, and a removal that waits for a push worker
/// (ADR-059, ADR-062).
#[tokio::test]
async fn push_handover_and_cleanups_complete_in_either_order() {
    use relay_server::infrastructure::{
        outbox::{ClaimedPush, HandoverOutcome, OutboxStore, PushHandoverStore},
        postgres::{outbox::PgOutboxStore, push_handover::PgPushHandoverStore},
    };
    use time::{Duration, OffsetDateTime};
    let (_container, url) = database::start().await;
    let config =
        DatabaseConfig::from_env(|key| (key == "RELAY_DATABASE_URL").then(|| url.clone())).unwrap();
    let pool = postgres::connect_pool(&config).await.unwrap();
    postgres::run_migrations(&pool).await.unwrap();
    let user = UserId(Uuid::now_v7());
    sqlx::query(
        "INSERT INTO users (id, handle, email, password_hash)
         VALUES ($1, 'alice', 'alice@example.com', 'hash')",
    )
    .bind(user.0)
    .execute(&pool)
    .await
    .unwrap();
    common::delete_user(&pool, user).await.unwrap();
    let insert = async |published_days_ago: Option<i32>| -> i64 {
        sqlx::query_scalar(
            "INSERT INTO outbox_events (topic, user_id, payload, published_at)
             VALUES ('push', $1, '{\"event_head\": 1}', now() - make_interval(days => $2))
             RETURNING id",
        )
        .bind(user.0)
        .bind(published_days_ago)
        .fetch_one(&pool)
        .await
        .unwrap()
    };
    let jobs = async || -> i64 {
        sqlx::query_scalar("SELECT count(*) FROM outbox_events")
            .fetch_one(&pool)
            .await
            .unwrap()
    };
    let users = PgUserRepository::new(pool.clone());
    let remove = async |tx: &mut postgres::PgTx| {
        remove_events_in(tx, user, 10, &users, &PgSyncRepository, &PgOutboxWriter)
            .await
            .unwrap()
    };
    let deadlocks = common::races::deadlock_count(&pool).await;

    // The handover holds its job; both clean-ups finish without it and without waiting for it.
    let expired = insert(Some(8)).await;
    let held = insert(None).await;
    common::races::pause_after(
        &pool,
        "UPDATE",
        "outbox_events",
        "NEW.published_at IS NOT NULL",
    )
    .await;
    let hold = common::races::hold_advisory(&pool).await;
    let mut store = PgPushHandoverStore::new(pool.clone());
    let handover = tokio::spawn(async move { store.handover_one().await });
    common::races::wait_for_wait_event_count(&pool, "advisory", 1).await;
    tokio::time::timeout(std::time::Duration::from_secs(60), async {
        let cutoff = OffsetDateTime::now_utc() - Duration::days(7);
        let mut cleanup = PgOutboxStore::new(pool.clone());
        assert_eq!(cleanup.delete_published_before(cutoff).await, Ok(1));
        let mut tx = pool.begin().await.unwrap();
        assert!(remove(&mut tx).await, "the held job is still there");
        tx.commit().await.unwrap();
    })
    .await
    .expect("clean-ups must not wait for the push worker");
    let left: Vec<i64> = sqlx::query_scalar("SELECT id FROM outbox_events")
        .fetch_all(&pool)
        .await
        .unwrap();
    assert_eq!(left, [held], "only {expired} was due for the clean-up");
    hold.rollback().await.unwrap();
    assert!(matches!(
        handover.await.unwrap(),
        Ok(HandoverOutcome::WithoutAttempt(_))
    ));
    let mut tx = pool.begin().await.unwrap();
    assert!(!remove(&mut tx).await, "the settled job goes next time");
    tx.commit().await.unwrap();
    assert_eq!(jobs().await, 0);

    // The removal holds the job: a claim passes it by, and a late failure waits and finds nothing.
    let id = insert(None).await;
    let mut tx = pool.begin().await.unwrap();
    assert!(!remove(&mut tx).await);
    let mut store = PgPushHandoverStore::new(pool.clone());
    assert_eq!(store.handover_one().await, Ok(HandoverOutcome::Empty));
    let failure = tokio::spawn(async move {
        let job = ClaimedPush { id, attempts: 0 };
        store
            .record_failure(job, OffsetDateTime::now_utc(), false)
            .await
    });
    common::races::wait_for_wait_event_count(&pool, "transactionid", 1).await;
    tx.commit().await.unwrap();
    assert_eq!(failure.await.unwrap(), Ok(false));
    assert_eq!(jobs().await, 0);
    assert_eq!(common::races::deadlock_count(&pool).await, deadlocks);
}
