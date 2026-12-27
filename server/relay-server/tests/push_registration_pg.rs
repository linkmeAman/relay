#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

#[path = "common/database.rs"]
mod database;
#[allow(dead_code)]
#[path = "common/races.rs"]
mod races;

use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use rand::{TryRng, rngs::SysRng};
use relay_domain::{DeviceId, SessionId, UserId};
use relay_server::{
    infrastructure::postgres::{
        self,
        auth::PgSessionRepository,
        devices::{PgDeviceRepository, PushRegistrationError},
    },
    modules::auth::{AuthenticatedCaller, ports::SessionRepository},
};
use sqlx::PgPool;
use time::{Duration, OffsetDateTime};
use uuid::Uuid;

async fn caller(pool: &PgPool, name: &str, now: OffsetDateTime) -> AuthenticatedCaller {
    let user = Uuid::now_v7();
    let device = Uuid::now_v7();
    let session = Uuid::now_v7();
    sqlx::query("INSERT INTO users (id, handle, email, password_hash) VALUES ($1, $2, $3, 'hash')")
        .bind(user)
        .bind(name)
        .bind(format!("{name}@example.test"))
        .execute(pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO devices (id, user_id, platform) VALUES ($1, $2, 'android')")
        .bind(device)
        .bind(user)
        .execute(pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO sessions (id, device_id, family_id, refresh_token_hash, expires_at) VALUES ($1, $2, $3, $4, $5)")
        .bind(session).bind(device).bind(Uuid::now_v7()).bind(session.as_bytes().as_slice())
        .bind(now + Duration::days(1)).execute(pool).await.unwrap();
    AuthenticatedCaller {
        user_id: UserId(user),
        device_id: DeviceId(device),
        session_id: SessionId(session),
    }
}

#[tokio::test]
async fn transfer_renew_collision_expiry_and_logout() {
    let (_container, url) = database::start().await;
    let pool = PgPool::connect(&url).await.unwrap();
    postgres::run_migrations(&pool).await.unwrap();
    let now =
        OffsetDateTime::from_unix_timestamp(OffsetDateTime::now_utc().unix_timestamp()).unwrap();
    let first = caller(&pool, "pushfirst", now).await;
    let second = caller(&pool, "pushsecond", now).await;
    let store = PgDeviceRepository::new(pool.clone());
    let mut random = [0u8; 3072];
    SysRng.try_fill_bytes(&mut random).unwrap();
    let token = URL_SAFE_NO_PAD.encode(random);
    assert_eq!(token.len(), 4096);
    let address = Some(("fcm", "token", token.as_str()));
    store
        .register_push_address(first, address, now)
        .await
        .unwrap();
    store
        .register_push_address(first, address, now + Duration::seconds(1))
        .await
        .unwrap();
    let (generation, registered): (i64, OffsetDateTime) =
        sqlx::query_as("SELECT push_generation, push_registered_at FROM devices WHERE id = $1")
            .bind(first.device_id.0)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(generation, 1);
    assert_eq!(registered, now + Duration::seconds(1));
    let attempt = Uuid::now_v7();
    sqlx::query("INSERT INTO push_attempts (id, user_id, device_id, push_generation, kind, conversation_id, event_seq, message_seq, expires_at) VALUES ($1, $2, $3, 1, 'message', $4, 1, 1, $5)")
        .bind(attempt).bind(first.user_id.0).bind(first.device_id.0).bind(Uuid::now_v7()).bind(now + Duration::days(1))
        .execute(&pool).await.unwrap();
    store
        .register_push_address(second, address, now + Duration::seconds(2))
        .await
        .unwrap();
    let old: (Option<String>, i64) =
        sqlx::query_as("SELECT push_token, push_generation FROM devices WHERE id = $1")
            .bind(first.device_id.0)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(old, (None, 2));
    let state: String = sqlx::query_scalar("SELECT state FROM push_attempts WHERE id = $1")
        .bind(attempt)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(state, "waiting");
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM devices WHERE push_token = $1")
        .bind(&token)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(count, 1);

    sqlx::query("CREATE FUNCTION reject_push_registration() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN RAISE EXCEPTION 'injected failure'; END $$")
        .execute(&pool).await.unwrap();
    sqlx::query("CREATE TRIGGER reject_push_registration BEFORE UPDATE ON devices FOR EACH ROW WHEN (OLD.push_token IS NULL AND NEW.push_token IS NOT NULL) EXECUTE FUNCTION reject_push_registration()")
        .execute(&pool).await.unwrap();
    assert!(matches!(
        store.register_push_address(first, address, now).await,
        Err(PushRegistrationError::Storage)
    ));
    sqlx::query("DROP TRIGGER reject_push_registration ON devices")
        .execute(&pool)
        .await
        .unwrap();
    let owner: Uuid = sqlx::query_scalar("SELECT id FROM devices WHERE push_token = $1")
        .bind(&token)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(owner, second.device_id.0);

    // Force a digest collision without needing to find a SHA-256 collision.
    sqlx::query("UPDATE devices SET push_token = 'different' WHERE id = $1")
        .bind(second.device_id.0)
        .execute(&pool)
        .await
        .unwrap();
    assert!(matches!(
        store.register_push_address(first, address, now).await,
        Err(PushRegistrationError::Collision)
    ));
    sqlx::query("UPDATE devices SET push_token = $2 WHERE id = $1")
        .bind(second.device_id.0)
        .bind(&token)
        .execute(&pool)
        .await
        .unwrap();

    assert_eq!(
        store
            .prune_push_addresses(now + Duration::seconds(2))
            .await
            .unwrap(),
        0
    );
    assert_eq!(
        store
            .prune_push_addresses(now + Duration::seconds(3))
            .await
            .unwrap(),
        1
    );
    store
        .register_push_address(first, address, now)
        .await
        .unwrap();
    let sessions = PgSessionRepository::new(pool.clone());
    sessions
        .revoke_session(first.session_id, now)
        .await
        .unwrap();
    assert!(matches!(
        store.register_push_address(first, address, now).await,
        Err(PushRegistrationError::Inactive)
    ));
    let remaining: Option<String> =
        sqlx::query_scalar("SELECT push_token FROM devices WHERE id = $1")
            .bind(first.device_id.0)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert!(remaining.is_none());

    let third = caller(&pool, "pushthird", now).await;
    let fourth = caller(&pool, "pushfourth", now).await;
    let (left, right) = tokio::join!(
        store.register_push_address(third, address, now),
        store.register_push_address(fourth, address, now),
    );
    left.unwrap();
    right.unwrap();
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM devices WHERE push_token = $1")
        .bind(&token)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(count, 1);

    // A previous server clears only the two original columns.
    sqlx::query("UPDATE devices SET push_provider = NULL, push_token = NULL WHERE push_token = $1")
        .bind(&token)
        .execute(&pool)
        .await
        .unwrap();
    store
        .register_push_address(third, address, now)
        .await
        .unwrap();

    let stopped = caller(&pool, "pushstopped", now).await;
    sessions
        .revoke_session(stopped.session_id, now)
        .await
        .unwrap();
    assert!(matches!(
        store.register_push_address(stopped, address, now).await,
        Err(PushRegistrationError::Inactive)
    ));

    let revoked = caller(&pool, "pushrevoked", now).await;
    sqlx::query("UPDATE devices SET revoked_at = $2 WHERE id = $1")
        .bind(revoked.device_id.0)
        .bind(now)
        .execute(&pool)
        .await
        .unwrap();
    assert!(matches!(
        store.register_push_address(revoked, address, now).await,
        Err(PushRegistrationError::Inactive)
    ));

    let deleted = caller(&pool, "pushdeleted", now).await;
    sqlx::query(
        "UPDATE users SET deleted_at = $2, email = NULL, password_hash = NULL WHERE id = $1",
    )
    .bind(deleted.user_id.0)
    .bind(now)
    .execute(&pool)
    .await
    .unwrap();
    assert!(matches!(
        store.register_push_address(deleted, address, now).await,
        Err(PushRegistrationError::Inactive)
    ));

    let family = caller(&pool, "pushfamily", now).await;
    sqlx::query("INSERT INTO sessions (id, device_id, family_id, refresh_token_hash, expires_at, revoked_at) SELECT $2, device_id, family_id, $3, expires_at, $4 FROM sessions WHERE id = $1")
        .bind(family.session_id.0).bind(Uuid::now_v7()).bind(b"revoked-family".as_slice()).bind(now)
        .execute(&pool).await.unwrap();
    assert!(matches!(
        store.register_push_address(family, address, now).await,
        Err(PushRegistrationError::Inactive)
    ));
}

#[tokio::test]
async fn logout_holding_device_lock_prevents_a_waiting_registration() {
    let (_container, url) = database::start().await;
    let pool = PgPool::connect(&url).await.unwrap();
    postgres::run_migrations(&pool).await.unwrap();
    let now = OffsetDateTime::now_utc();
    let current = caller(&pool, "pushrace", now).await;
    let store = PgDeviceRepository::new(pool.clone());
    let sessions = PgSessionRepository::new(pool.clone());
    races::pause_after(&pool, "UPDATE", "sessions", "NEW.revoked_at IS NOT NULL").await;
    let blocker = races::hold_advisory(&pool).await;
    let revoke =
        tokio::spawn(async move { sessions.revoke_session(current.session_id, now).await });
    races::wait_for_wait_event_count(&pool, "advisory", 1).await;
    let lock_err = sqlx::query("SELECT id FROM devices WHERE id = $1 FOR UPDATE NOWAIT")
        .bind(current.device_id.0)
        .fetch_one(&pool)
        .await
        .expect_err("revoke_session must lock the device before revoking the session");
    assert_eq!(
        relay_server::infrastructure::postgres::failure::sqlstate(&lock_err).as_deref(),
        Some("55P03")
    );
    let register = tokio::spawn(async move {
        store
            .register_push_address(current, Some(("fcm", "token", "race")), now)
            .await
    });
    races::wait_for_wait_event_count(&pool, "transactionid", 1).await;
    blocker.commit().await.unwrap();
    revoke.await.unwrap().unwrap();
    assert!(matches!(
        register.await.unwrap(),
        Err(PushRegistrationError::Inactive)
    ));
    let token: Option<String> = sqlx::query_scalar("SELECT push_token FROM devices WHERE id = $1")
        .bind(current.device_id.0)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert!(token.is_none());
}

#[tokio::test]
async fn registration_holding_device_lock_finishes_before_logout_clears_it() {
    let (_container, url) = database::start().await;
    let pool = PgPool::connect(&url).await.unwrap();
    postgres::run_migrations(&pool).await.unwrap();
    let now = OffsetDateTime::now_utc();
    let current = caller(&pool, "pushracefirst", now).await;
    let store = PgDeviceRepository::new(pool.clone());
    let sessions = PgSessionRepository::new(pool.clone());
    let mut session_lock = pool.begin().await.unwrap();
    sqlx::query("SELECT id FROM sessions WHERE id = $1 FOR UPDATE")
        .bind(current.session_id.0)
        .fetch_one(&mut *session_lock)
        .await
        .unwrap();
    let register = store.register_push_address(current, Some(("fcm", "token", "race")), now);
    tokio::pin!(register);
    let mut device_locked = false;
    for _ in 0..10000 {
        assert!(futures_util::poll!(&mut register).is_pending());
        if sqlx::query("SELECT id FROM devices WHERE id = $1 FOR UPDATE NOWAIT")
            .bind(current.device_id.0)
            .fetch_one(&pool)
            .await
            .is_err()
        {
            device_locked = true;
            break;
        }
        tokio::task::yield_now().await;
    }
    assert!(device_locked);
    let logout = sessions.revoke_session(current.session_id, now);
    tokio::pin!(logout);
    assert!(futures_util::poll!(&mut logout).is_pending());
    session_lock.commit().await.unwrap();
    let (registered, logged_out) = tokio::join!(register, logout);
    registered.unwrap();
    logged_out.unwrap();
    let (token, generation): (Option<String>, i64) =
        sqlx::query_as("SELECT push_token, push_generation FROM devices WHERE id = $1")
            .bind(current.device_id.0)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert!(token.is_none());
    assert_eq!(generation, 2);
}

#[tokio::test]
async fn retention_clears_only_addresses_older_than_270_days() {
    let (_container, url) = database::start().await;
    let pool = PgPool::connect(&url).await.unwrap();
    postgres::run_migrations(&pool).await.unwrap();
    let now =
        OffsetDateTime::from_unix_timestamp(OffsetDateTime::now_utc().unix_timestamp()).unwrap();
    let old = caller(&pool, "pushold", now).await;
    let recent = caller(&pool, "pushrecent", now).await;
    let store = PgDeviceRepository::new(pool.clone());
    let cutoff = now - Duration::days(270);
    store
        .register_push_address(
            old,
            Some(("fcm", "token", "old")),
            cutoff - Duration::seconds(1),
        )
        .await
        .unwrap();
    store
        .register_push_address(
            recent,
            Some(("fcm", "token", "recent")),
            cutoff + Duration::seconds(1),
        )
        .await
        .unwrap();
    assert_eq!(store.prune_push_addresses(cutoff).await.unwrap(), 1);
    let rows: Vec<(Option<String>, i64)> = sqlx::query_as("SELECT push_token, push_generation FROM devices WHERE id = ANY($1) ORDER BY push_generation DESC")
        .bind(&[old.device_id.0, recent.device_id.0][..]).fetch_all(&pool).await.unwrap();
    assert_eq!(rows, vec![(None, 2), (Some("recent".into()), 1)]);
}

#[tokio::test]
async fn logout_failure_rolls_back_address_and_session() {
    let (_container, url) = database::start().await;
    let pool = PgPool::connect(&url).await.unwrap();
    postgres::run_migrations(&pool).await.unwrap();
    let now = OffsetDateTime::now_utc();
    let current = caller(&pool, "pushrollback", now).await;
    let store = PgDeviceRepository::new(pool.clone());
    store
        .register_push_address(current, Some(("fcm", "token", "rollback")), now)
        .await
        .unwrap();
    sqlx::query("CREATE FUNCTION reject_logout() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN RAISE EXCEPTION 'injected logout failure'; END $$")
        .execute(&pool).await.unwrap();
    sqlx::query("CREATE TRIGGER reject_logout BEFORE UPDATE ON sessions FOR EACH ROW WHEN (NEW.revoked_at IS NOT NULL) EXECUTE FUNCTION reject_logout()")
        .execute(&pool).await.unwrap();
    let sessions = PgSessionRepository::new(pool.clone());
    assert!(
        sessions
            .revoke_session(current.session_id, now)
            .await
            .is_err()
    );
    let row: (Option<String>, i64, Option<OffsetDateTime>) = sqlx::query_as("SELECT d.push_token, d.push_generation, s.revoked_at FROM devices d JOIN sessions s ON s.device_id = d.id WHERE s.id = $1")
        .bind(current.session_id.0).fetch_one(&pool).await.unwrap();
    assert_eq!(row, (Some("rollback".into()), 1, None));
    sqlx::query("DROP TRIGGER reject_logout ON sessions")
        .execute(&pool)
        .await
        .unwrap();
    sessions
        .revoke_session(current.session_id, now)
        .await
        .unwrap();
    assert!(matches!(
        store
            .register_push_address(current, Some(("fcm", "token", "rollback")), now)
            .await,
        Err(PushRegistrationError::Inactive)
    ));
}

type PushDeviceRow = (
    Option<String>,
    Option<String>,
    Option<String>,
    Option<Vec<u8>>,
    Option<OffsetDateTime>,
    i64,
);

#[tokio::test]
async fn competing_registrations_transfer_one_complete_owner() {
    let (_container, url) = database::start().await;
    let pool = PgPool::connect(&url).await.unwrap();
    postgres::run_migrations(&pool).await.unwrap();
    let now = OffsetDateTime::now_utc();
    let old = caller(&pool, "raceold", now).await;
    let first = caller(&pool, "raceone", now).await;
    let second = caller(&pool, "racetwo", now).await;
    let store = PgDeviceRepository::new(pool.clone());
    let address = Some(("fcm", "token", "contended"));
    store
        .register_push_address(old, address, now)
        .await
        .unwrap();
    let attempt = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO push_attempts (id, user_id, device_id, push_generation, kind, conversation_id, event_seq, message_seq, expires_at)
         VALUES ($1, $2, $3, 1, 'message', $4, 1, 1, $5)",
    )
    .bind(attempt)
    .bind(old.user_id.0)
    .bind(old.device_id.0)
    .bind(Uuid::now_v7())
    .bind(now + Duration::days(1))
    .execute(&pool)
    .await
    .unwrap();
    let mut lock = pool.begin().await.unwrap();
    sqlx::query("SELECT id FROM devices WHERE id = $1 FOR UPDATE")
        .bind(old.device_id.0)
        .fetch_one(&mut *lock)
        .await
        .unwrap();
    let a = tokio::spawn({
        let store = store.clone();
        async move { store.register_push_address(first, address, now).await }
    });
    let b = tokio::spawn({
        let store = store.clone();
        async move { store.register_push_address(second, address, now).await }
    });
    races::wait_for_lock_count(&pool, 2).await;
    lock.commit().await.unwrap();
    a.await.unwrap().unwrap();
    b.await.unwrap().unwrap();
    let rows: Vec<PushDeviceRow> = sqlx::query_as(
        "SELECT push_provider, push_address_type, push_token, push_address_digest, push_registered_at, push_generation
         FROM devices WHERE id = ANY($1)",
    )
    .bind(&[old.device_id.0, first.device_id.0, second.device_id.0][..])
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(rows.len(), 3);
    assert_eq!(
        rows.iter()
            .filter(|r| r.2.as_deref() == Some("contended"))
            .count(),
        1
    );
    for (provider, kind, token, digest, registered_at, generation) in rows {
        if token.is_some() {
            assert_eq!(provider.as_deref(), Some("fcm"));
            assert_eq!(kind.as_deref(), Some("token"));
            assert!(digest.is_some());
            assert!(registered_at.is_some());
        } else {
            assert!(
                provider.is_none() && kind.is_none() && digest.is_none() && registered_at.is_none()
            );
        }
        assert!(generation >= 1);
    }
    let attempt_state: String = sqlx::query_scalar("SELECT state FROM push_attempts WHERE id = $1")
        .bind(attempt)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(attempt_state, "waiting");

    // Two devices concurrently registering a previously unowned address serialize on
    // the digest advisory lock and settle without a unique violation or retry.
    let third = caller(&pool, "racethree", now).await;
    let fourth = caller(&pool, "racefour", now).await;
    let fresh = Some(("fcm", "token", "unowned-race"));
    let mut fresh_lock = pool.begin().await.unwrap();
    sqlx::query("SELECT id FROM devices WHERE id = ANY($1) ORDER BY id FOR UPDATE")
        .bind(&[third.device_id.0, fourth.device_id.0][..])
        .fetch_all(&mut *fresh_lock)
        .await
        .unwrap();
    let left = tokio::spawn({
        let store = store.clone();
        async move {
            store
                .register_push_address_without_retry(third, fresh, now)
                .await
        }
    });
    let right = tokio::spawn({
        let store = store.clone();
        async move {
            store
                .register_push_address_without_retry(fourth, fresh, now)
                .await
        }
    });
    races::wait_for_lock_count(&pool, 2).await;
    fresh_lock.commit().await.unwrap();
    left.await.unwrap().unwrap();
    right.await.unwrap().unwrap();
    let fresh_rows: Vec<PushDeviceRow> = sqlx::query_as(
        "SELECT push_provider, push_address_type, push_token, push_address_digest, push_registered_at, push_generation
         FROM devices WHERE id = ANY($1)",
    )
    .bind(&[third.device_id.0, fourth.device_id.0][..])
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(fresh_rows.len(), 2);
    assert_eq!(
        fresh_rows
            .iter()
            .filter(|r| r.2.as_deref() == Some("unowned-race"))
            .count(),
        1
    );
    for (provider, kind, token, digest, registered_at, generation) in fresh_rows {
        if token.is_some() {
            assert_eq!(provider.as_deref(), Some("fcm"));
            assert_eq!(kind.as_deref(), Some("token"));
            assert!(digest.is_some());
            assert!(registered_at.is_some());
        } else {
            assert!(
                provider.is_none() && kind.is_none() && digest.is_none() && registered_at.is_none()
            );
        }
        assert!(generation >= 1);
    }
}

#[tokio::test]
async fn scheduled_address_retention_drains_batches_and_stops() {
    let (_container, url) = database::start().await;
    let pool = PgPool::connect(&url).await.unwrap();
    postgres::run_migrations(&pool).await.unwrap();
    let now =
        OffsetDateTime::from_unix_timestamp(OffsetDateTime::now_utc().unix_timestamp()).unwrap();
    let user = caller(&pool, "retentionbatch", now).await.user_id;
    // Rows are stamped at real `now`, while the injected Clock is 271 days ahead,
    // proving retention reads the Clock rather than wall time.
    sqlx::query(
        "INSERT INTO devices (id, user_id, platform, push_provider, push_address_type, push_token, push_registered_at, push_generation)
         SELECT gen_random_uuid(), $1, 'android', 'fcm', 'token', 'old', $2, 1 FROM generate_series(1, 1001)",
    )
    .bind(user.0)
    .bind(now)
    .execute(&pool)
    .await
    .unwrap();
    struct FixedClock(std::time::SystemTime);
    impl relay_domain::Clock for FixedClock {
        fn now(&self) -> relay_domain::Timestamp {
            relay_domain::Timestamp(self.0)
        }
    }
    let metrics = std::sync::Arc::new(relay_server::observability::ServerMetrics::new());
    let cancel = tokio_util::sync::CancellationToken::new();
    let future_now = now + Duration::days(271);
    let task = tokio::spawn(PgDeviceRepository::new(pool.clone()).run_push_retention(
        FixedClock(future_now.into()),
        metrics.clone(),
        cancel.clone(),
    ));
    tokio::time::timeout(std::time::Duration::from_secs(30), async {
        loop {
            if metrics.encode_prometheus_text().unwrap().lines().any(|line| {
                line == "relay_retention_runs_total{job=\"push_address_cleanup\",outcome=\"ok\"} 1"
            }) {
                break;
            }
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
    let left: i64 = sqlx::query_scalar("SELECT count(*) FROM devices WHERE push_token IS NOT NULL")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(left, 0);
    let cleared: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM devices WHERE push_generation = 2 AND push_registered_at IS NULL",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(cleared, 1001);
    cancel.cancel();
    tokio::time::timeout(std::time::Duration::from_secs(5), task)
        .await
        .unwrap()
        .unwrap();
}

#[tokio::test]
async fn address_retention_stops_between_batches_and_reports_errors() {
    let (_container, url) = database::start().await;
    let pool = PgPool::connect(&url).await.unwrap();
    postgres::run_migrations(&pool).await.unwrap();
    let now =
        OffsetDateTime::from_unix_timestamp(OffsetDateTime::now_utc().unix_timestamp()).unwrap();
    let user = caller(&pool, "retentioncancel", now).await.user_id;
    let older = now - Duration::seconds(2);
    let newer = now - Duration::seconds(1);
    sqlx::query(
        "INSERT INTO devices (id, user_id, platform, push_provider, push_address_type, push_token, push_registered_at, push_generation)
         SELECT gen_random_uuid(), $1, 'android', 'fcm', 'token', 'old', $2, 1 FROM generate_series(1, 1000)",
    )
    .bind(user.0)
    .bind(older)
    .execute(&pool)
    .await
    .unwrap();
    let held_id = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO devices (id, user_id, platform, push_provider, push_address_type, push_token, push_registered_at, push_generation)
         VALUES ($1, $2, 'android', 'fcm', 'token', 'held', $3, 1)",
    )
    .bind(held_id)
    .bind(user.0)
    .bind(newer)
    .execute(&pool)
    .await
    .unwrap();
    let mut hold = pool.begin().await.unwrap();
    sqlx::query("SELECT id FROM devices WHERE id = $1 FOR UPDATE")
        .bind(held_id)
        .fetch_one(&mut *hold)
        .await
        .unwrap();

    struct FixedClock(std::time::SystemTime);
    impl relay_domain::Clock for FixedClock {
        fn now(&self) -> relay_domain::Timestamp {
            relay_domain::Timestamp(self.0)
        }
    }
    let metrics = std::sync::Arc::new(relay_server::observability::ServerMetrics::new());
    let cancel = tokio_util::sync::CancellationToken::new();
    let future_now = now + Duration::days(271);
    let task = tokio::spawn(PgDeviceRepository::new(pool.clone()).run_push_retention(
        FixedClock(future_now.into()),
        metrics.clone(),
        cancel.clone(),
    ));
    // Wait until the first 1000-row batch finishes and the second blocks on the held row.
    tokio::time::timeout(std::time::Duration::from_secs(30), async {
        loop {
            let left: i64 =
                sqlx::query_scalar("SELECT count(*) FROM devices WHERE push_token IS NOT NULL")
                    .fetch_one(&pool)
                    .await
                    .unwrap();
            if left == 1 {
                break;
            }
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
    cancel.cancel();
    tokio::time::timeout(std::time::Duration::from_secs(5), task)
        .await
        .unwrap()
        .unwrap();
    hold.commit().await.unwrap();
    assert!(
        metrics
            .encode_prometheus_text()
            .unwrap()
            .lines()
            .any(|line| {
                line == "relay_retention_runs_total{job=\"push_address_cleanup\",outcome=\"ok\"} 0"
            })
    );

    let closed = sqlx::postgres::PgPoolOptions::new()
        .connect_lazy("postgres://localhost/relay")
        .unwrap();
    closed.close().await;
    let err_metrics = std::sync::Arc::new(relay_server::observability::ServerMetrics::new());
    let err_cancel = tokio_util::sync::CancellationToken::new();
    let err_task = tokio::spawn(PgDeviceRepository::new(closed).run_push_retention(
        FixedClock(future_now.into()),
        err_metrics.clone(),
        err_cancel.clone(),
    ));
    tokio::time::timeout(std::time::Duration::from_secs(10), async {
        loop {
            if err_metrics
                .encode_prometheus_text()
                .unwrap()
                .lines()
                .any(|line| {
                    line == "relay_retention_runs_total{job=\"push_address_cleanup\",outcome=\"error\"} 1"
                })
            {
                break;
            }
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
    err_cancel.cancel();
    tokio::time::timeout(std::time::Duration::from_secs(5), err_task)
        .await
        .unwrap()
        .unwrap();
}
