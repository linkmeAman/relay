#![allow(clippy::unwrap_used, clippy::expect_used)]
#[path = "common/database.rs"]
mod database;

mod common;

use relay_domain::UserId;
use relay_server::{
    config::DatabaseConfig,
    infrastructure::postgres::{
        self, PgTx, PgUnitOfWork, auth::PgSessionRepository,
        conversations::PgConversationRepository, deletion_jobs::PgDeletionJobs,
        deletion_matching::PgRemovalMatching, devices::PgDeviceRepository,
        email_codes::PgEmailCodeRepository, messaging::PgMessageRepository, outbox::PgOutboxWriter,
        push_attempts::PgRemovalPushAttempts, sync::PgSyncRepository, users::PgUserRepository,
    },
    modules::{
        deletion::{CleanupError, DeletionMetrics, DeletionWorker, RemovalMatching},
        uow::StorageError,
    },
};
use sqlx::PgPool;
use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
};

use time::OffsetDateTime;
use tokio::sync::Notify;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

#[derive(Default)]
struct TestMetrics {
    failed: AtomicU64,
    open: AtomicU64,
    updated: Notify,
}

impl DeletionMetrics for TestMetrics {
    fn set_open(&self, count: u64, _: u64) {
        self.open.store(count, Ordering::Relaxed);
        if count == 0 {
            self.updated.notify_one();
        }
    }

    fn batch_failed(&self) {
        self.failed.fetch_add(1, Ordering::Relaxed);
    }
}

async fn setup() -> (database::Guard, PgPool) {
    let (container, url) = database::start().await;
    let config =
        DatabaseConfig::from_env(|key| (key == "RELAY_DATABASE_URL").then(|| url.clone())).unwrap();
    let pool = postgres::connect_pool(&config).await.unwrap();
    postgres::run_migrations(&pool).await.unwrap();
    (container, pool)
}

fn make_worker<M: RemovalMatching<PgTx>>(
    pool: PgPool,
    matching: M,
    metrics: Arc<dyn DeletionMetrics>,
) -> DeletionWorker<
    PgUnitOfWork,
    PgConversationRepository,
    PgMessageRepository,
    PgUserRepository,
    PgSyncRepository,
    PgOutboxWriter,
    PgDeviceRepository,
    PgSessionRepository,
    PgEmailCodeRepository,
    PgRemovalPushAttempts,
    M,
    PgDeletionJobs,
> {
    DeletionWorker {
        uow: PgUnitOfWork::new(pool.clone()),
        chats: PgConversationRepository,
        messages: PgMessageRepository,
        users: PgUserRepository::new(pool.clone()),
        sync: PgSyncRepository,
        outbox: PgOutboxWriter,
        devices: PgDeviceRepository::new(pool.clone()),
        sessions: PgSessionRepository::new(pool.clone()),
        credentials: PgEmailCodeRepository::new(pool.clone()),
        push: PgRemovalPushAttempts,
        matching,
        jobs: PgDeletionJobs(pool),
        metrics,
    }
}

async fn create_job_in(
    tx: &mut PgTx,
    user: UserId,
    now: OffsetDateTime,
    pool: &PgPool,
) -> Result<(), CleanupError> {
    relay_server::modules::deletion::create_job_in(
        tx,
        user,
        now,
        &PgUserRepository::new(pool.clone()),
        &PgDeletionJobs(pool.clone()),
    )
    .await
}

async fn user(pool: &PgPool) -> UserId {
    let id = UserId(Uuid::now_v7());
    let name = id.0.simple().to_string();
    sqlx::query("INSERT INTO users (id,handle,email,password_hash) VALUES ($1,$2,$3,'hash')")
        .bind(id.0)
        .bind(&name)
        .bind(format!("{name}@example.com"))
        .execute(pool)
        .await
        .unwrap();
    id
}
async fn job(pool: &PgPool, user: UserId) {
    common::delete_user(pool, user).await.unwrap();
    let mut tx = pool.begin().await.unwrap();
    create_job_in(&mut tx, user, OffsetDateTime::now_utc(), pool)
        .await
        .unwrap();
    tx.commit().await.unwrap();
}

#[tokio::test]
async fn creation_retry_fairness_and_lease_takeover() {
    let (_container, pool) = setup().await;
    let a = user(&pool).await;
    let b = user(&pool).await;
    let mut tx = pool.begin().await.unwrap();
    assert_eq!(
        create_job_in(&mut tx, a, OffsetDateTime::now_utc(), &pool).await,
        Err(CleanupError::AuthorNotDeleted)
    );
    tx.rollback().await.unwrap();
    common::delete_user(&pool, a).await.unwrap();
    let mut tx = pool.begin().await.unwrap();
    create_job_in(&mut tx, a, OffsetDateTime::now_utc(), &pool)
        .await
        .unwrap();
    tx.rollback().await.unwrap();
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM deletion_jobs WHERE user_id=$1")
        .bind(a.0)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(count, 0);
    let mut tx = pool.begin().await.unwrap();
    create_job_in(&mut tx, a, OffsetDateTime::now_utc(), &pool)
        .await
        .unwrap();
    create_job_in(&mut tx, a, OffsetDateTime::now_utc(), &pool)
        .await
        .unwrap();
    tx.commit().await.unwrap();
    job(&pool, b).await;
    sqlx::query("UPDATE deletion_jobs SET leased_until=clock_timestamp()+interval '1 hour' WHERE user_id=$1").bind(a.0).execute(&pool).await.unwrap();
    let worker = make_worker(
        pool.clone(),
        PgRemovalMatching::new(pool.clone()),
        Arc::new(TestMetrics::default()),
    );
    worker.run_once(1).await.unwrap();
    let finished: bool =
        sqlx::query_scalar("SELECT finished_at IS NOT NULL FROM deletion_jobs WHERE user_id=$1")
            .bind(b.0)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert!(finished);
    sqlx::query("UPDATE deletion_jobs SET leased_until=clock_timestamp()-interval '1 second' WHERE user_id=$1").bind(a.0).execute(&pool).await.unwrap();
    worker.run_once(1).await.unwrap();
    let row: (bool, i64) = sqlx::query_as(
        "SELECT finished_at IS NOT NULL, lease_token FROM deletion_jobs WHERE user_id=$1",
    )
    .bind(a.0)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(row, (true, 1));
}

#[tokio::test]
async fn one_batch_at_a_time_parks_three_chats_and_preserves_peers() {
    let (_container, pool) = setup().await;
    let author = user(&pool).await;
    let mut peers = Vec::new();
    for _ in 0..3 {
        let peer = user(&pool).await;
        peers.push(peer.0);
        let chat = Uuid::now_v7();
        let device = Uuid::now_v7();
        sqlx::query("INSERT INTO devices (id,user_id,platform) VALUES ($1,$2,'ios')")
            .bind(device)
            .bind(author.0)
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("INSERT INTO conversations (id,kind,direct_key) VALUES ($1,'direct',$2)")
            .bind(chat)
            .bind(chat.to_string())
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query(
            "INSERT INTO conversation_counters (conversation_id,last_sequence) VALUES ($1,1)",
        )
        .bind(chat)
        .execute(&pool)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO conversation_members (conversation_id,user_id) VALUES ($1,$2),($1,$3)",
        )
        .bind(chat)
        .bind(author.0)
        .bind(peer.0)
        .execute(&pool)
        .await
        .unwrap();
        sqlx::query("INSERT INTO messages (id,conversation_id,sequence_number,sender_id,sender_device_id,client_message_id,content_type) VALUES ($1,$2,1,$3,$4,$5,'text/plain')").bind(Uuid::now_v7()).bind(chat).bind(author.0).bind(device).bind(Uuid::now_v7()).execute(&pool).await.unwrap();
    }
    let peers_before: Vec<(Uuid, String, Option<String>)> =
        sqlx::query_as("SELECT id,handle,email FROM users WHERE id=ANY($1) ORDER BY id")
            .bind(&peers)
            .fetch_all(&pool)
            .await
            .unwrap();
    let chat_report = Uuid::now_v7();
    sqlx::query("INSERT INTO chat_reports (id,reporter,reported,conversation_id,reason) SELECT $1,$2,$3,id,'spam' FROM conversations LIMIT 1")
        .bind(chat_report).bind(peers[0]).bind(author.0).execute(&pool).await.unwrap();
    let report = Uuid::now_v7();
    sqlx::query("INSERT INTO taste_reports (id,reporter,reported,introduction_id,reason) VALUES ($1,$2,$3,$4,'spam')")
        .bind(report)
        .bind(peers[0])
        .bind(author.0)
        .bind(Uuid::now_v7())
        .execute(&pool)
        .await
        .unwrap();
    let membership = Uuid::now_v7();
    let card = Uuid::now_v7();
    sqlx::query("INSERT INTO contact_stops (from_user,to_user,reason) VALUES ($1,$2,'block'),($2,$1,'block')")
        .bind(author.0).bind(peers[0]).execute(&pool).await.unwrap();
    sqlx::query("INSERT INTO taste_adult_answers (user_id,answer,answered_at) VALUES ($1,'confirmed',now())")
        .bind(author.0).execute(&pool).await.unwrap();
    sqlx::query("INSERT INTO taste_memberships (id,user_id,nickname,city,language,intent,humour_tags,consent_version,consented_at,introductions_enabled,paused,generation,joined_at) VALUES ($1,$2,'name','city','en','open','{}','1',now(),true,false,0,now())")
        .bind(membership).bind(author.0).execute(&pool).await.unwrap();
    sqlx::query("INSERT INTO taste_cards (id,position,language,description,picture_hash,rights_record) VALUES ($1,1,'en','card','\\x0102','rights')")
        .bind(card).execute(&pool).await.unwrap();
    sqlx::query("INSERT INTO taste_answers (membership_id,card_id,answer,answered_at) VALUES ($1,$2,'like',now())")
        .bind(membership).bind(card).execute(&pool).await.unwrap();
    job(&pool, author).await;
    let worker = make_worker(
        pool.clone(),
        PgRemovalMatching::new(pool.clone()),
        Arc::new(TestMetrics::default()),
    );
    for _ in 0..12 {
        worker.run_once(1).await.unwrap();
    }
    let finished: bool =
        sqlx::query_scalar("SELECT finished_at IS NOT NULL FROM deletion_jobs WHERE user_id=$1")
            .bind(author.0)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert!(finished);
    let notices: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM user_events WHERE actor_id=$1 AND event_type='message.parked'",
    )
    .bind(author.0)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(notices, 3);
    let left: i64 = sqlx::query_scalar("SELECT count(*) FROM messages WHERE sender_id=$1 AND (parked_at IS NULL OR sender_device_id IS NOT NULL)").bind(author.0).fetch_one(&pool).await.unwrap();
    assert_eq!(left, 0);
    let matching_left: i64 = sqlx::query_scalar("SELECT (SELECT count(*) FROM contact_stops WHERE from_user=$1 OR to_user=$1) + (SELECT count(*) FROM taste_memberships WHERE user_id=$1) + (SELECT count(*) FROM taste_answers WHERE membership_id=$2)")
        .bind(author.0).bind(membership).fetch_one(&pool).await.unwrap();
    assert_eq!(matching_left, 0);
    let report_exists: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM taste_reports WHERE id=$1 AND reported=$2)",
    )
    .bind(report)
    .bind(author.0)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert!(report_exists);
    let chat_report_exists: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM chat_reports WHERE id=$1 AND reported=$2)",
    )
    .bind(chat_report)
    .bind(author.0)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert!(chat_report_exists);
    let peers_after: Vec<(Uuid, String, Option<String>)> =
        sqlx::query_as("SELECT id,handle,email FROM users WHERE id=ANY($1) ORDER BY id")
            .bind(&peers)
            .fetch_all(&pool)
            .await
            .unwrap();
    assert_eq!(peers_before, peers_after);
    let mut tx = pool.begin().await.unwrap();
    let remaining = relay_server::modules::deletion::nothing_left(
        &mut tx,
        author,
        &PgMessageRepository,
        &PgConversationRepository,
        &PgEmailCodeRepository::new(pool.clone()),
        &PgDeviceRepository::new(pool.clone()),
        &PgRemovalPushAttempts,
        &PgSyncRepository,
        &PgOutboxWriter,
    )
    .await
    .unwrap();
    assert_eq!(
        remaining,
        relay_server::modules::deletion::Remaining::default()
    );
}

struct Failing(UserId);
impl RemovalMatching<PgTx> for Failing {
    async fn remove_all(&self, _: &mut PgTx, _: UserId) -> Result<(), StorageError> {
        Ok(())
    }
    async fn left(&self, _: &mut PgTx, user: UserId) -> Result<bool, StorageError> {
        if user == self.0 {
            Err(StorageError)
        } else {
            Ok(false)
        }
    }
}

#[tokio::test]
async fn failure_backs_off_without_stopping_other_jobs() {
    let (_container, pool) = setup().await;
    let a = user(&pool).await;
    let b = user(&pool).await;
    job(&pool, a).await;
    job(&pool, b).await;
    let metrics = Arc::new(TestMetrics::default());
    let worker = make_worker(pool.clone(), Failing(a), metrics.clone());
    worker.run_once(2).await.unwrap();
    let failure: (i32, bool) = sqlx::query_as(
        "SELECT failures, next_attempt_at > clock_timestamp() FROM deletion_jobs WHERE user_id=$1",
    )
    .bind(a.0)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(failure, (1, true));
    let finished: bool =
        sqlx::query_scalar("SELECT finished_at IS NOT NULL FROM deletion_jobs WHERE user_id=$1")
            .bind(b.0)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert!(finished);
    assert_eq!(metrics.failed.load(Ordering::Relaxed), 1);
}

#[tokio::test]
async fn simultaneous_workers_and_deleted_peers_do_not_deadlock() {
    let (_container, pool) = setup().await;
    let a = user(&pool).await;
    let b = user(&pool).await;
    let chat = Uuid::now_v7();
    sqlx::query("INSERT INTO conversations (id,kind,direct_key) VALUES ($1,'direct',$2)")
        .bind(chat)
        .bind(chat.to_string())
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO conversation_counters (conversation_id,last_sequence) VALUES ($1,2)")
        .bind(chat)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO conversation_members (conversation_id,user_id) VALUES ($1,$2),($1,$3)",
    )
    .bind(chat)
    .bind(a.0)
    .bind(b.0)
    .execute(&pool)
    .await
    .unwrap();
    for (seq, user) in [(1_i64, a), (2, b)] {
        let device = Uuid::now_v7();
        sqlx::query("INSERT INTO devices (id,user_id,platform) VALUES ($1,$2,'ios')")
            .bind(device)
            .bind(user.0)
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("INSERT INTO messages (id,conversation_id,sequence_number,sender_id,sender_device_id,client_message_id,content_type) VALUES ($1,$2,$3,$4,$5,$6,'text/plain')").bind(Uuid::now_v7()).bind(chat).bind(seq).bind(user.0).bind(device).bind(Uuid::now_v7()).execute(&pool).await.unwrap();
    }
    job(&pool, a).await;
    job(&pool, b).await;
    let deadlocks = common::races::deadlock_count(&pool).await;
    let first = make_worker(
        pool.clone(),
        PgRemovalMatching::new(pool.clone()),
        Arc::new(TestMetrics::default()),
    );
    let second = make_worker(
        pool.clone(),
        PgRemovalMatching::new(pool.clone()),
        Arc::new(TestMetrics::default()),
    );
    for _ in 0..8 {
        let (x, y) = tokio::join!(first.run_once(1), second.run_once(1));
        x.unwrap();
        y.unwrap();
    }
    let finished: i64 =
        sqlx::query_scalar("SELECT count(*) FROM deletion_jobs WHERE finished_at IS NOT NULL")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(finished, 2);
    assert_eq!(common::races::deadlock_count(&pool).await, deadlocks);
}

struct Paused {
    inner: PgRemovalMatching,
    entered: Arc<tokio::sync::Notify>,
    resume: Arc<tokio::sync::Notify>,
}
impl RemovalMatching<PgTx> for Paused {
    async fn remove_all(&self, tx: &mut PgTx, user: UserId) -> Result<(), StorageError> {
        self.inner.remove_all(tx, user).await
    }
    async fn left(&self, tx: &mut PgTx, user: UserId) -> Result<bool, StorageError> {
        self.entered.notify_one();
        self.resume.notified().await;
        self.inner.left(tx, user).await
    }
}

#[tokio::test]
async fn expired_worker_cannot_finish_after_lease_is_taken() {
    let (_container, pool) = setup().await;
    let a = user(&pool).await;
    job(&pool, a).await;
    let entered = Arc::new(tokio::sync::Notify::new());
    let resume = Arc::new(tokio::sync::Notify::new());
    let worker = make_worker(
        pool.clone(),
        Paused {
            inner: PgRemovalMatching::new(pool.clone()),
            entered: entered.clone(),
            resume: resume.clone(),
        },
        Arc::new(TestMetrics::default()),
    );
    let task = tokio::spawn(async move { worker.run_once(10).await });
    entered.notified().await;
    sqlx::query("UPDATE deletion_jobs SET leased_until=clock_timestamp()-interval '1 second', lease_token=lease_token+1 WHERE user_id=$1").bind(a.0).execute(&pool).await.unwrap();
    resume.notify_one();
    // The closing check calls the port a second time.
    entered.notified().await;
    resume.notify_one();
    assert_eq!(task.await.unwrap().unwrap(), 1);
    let finished: bool =
        sqlx::query_scalar("SELECT finished_at IS NOT NULL FROM deletion_jobs WHERE user_id=$1")
            .bind(a.0)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert!(!finished);
    let replacement = make_worker(
        pool.clone(),
        PgRemovalMatching::new(pool.clone()),
        Arc::new(TestMetrics::default()),
    );
    replacement.run_once(1).await.unwrap();
    let finished: bool =
        sqlx::query_scalar("SELECT finished_at IS NOT NULL FROM deletion_jobs WHERE user_id=$1")
            .bind(a.0)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert!(finished);
}

#[tokio::test]
async fn a_pass_that_cannot_claim_is_counted_and_still_reports_open_jobs() {
    let (_container, pool) = setup().await;
    let a = user(&pool).await;
    job(&pool, a).await;
    for statement in [
        "CREATE FUNCTION refuse() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN RAISE EXCEPTION 'refused'; END $$",
        "CREATE TRIGGER refuse BEFORE UPDATE ON deletion_jobs FOR EACH ROW EXECUTE FUNCTION refuse()",
    ] {
        sqlx::query(statement).execute(&pool).await.unwrap();
    }
    let metrics = Arc::new(TestMetrics::default());
    let worker = make_worker(
        pool.clone(),
        PgRemovalMatching::new(pool.clone()),
        metrics.clone(),
    );
    let cancel = CancellationToken::new();
    let task = tokio::spawn(worker.run(cancel.clone()));
    tokio::time::timeout(std::time::Duration::from_secs(30), async {
        while metrics.failed.load(Ordering::Relaxed) == 0 {
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("a failed pass must be counted");
    assert_eq!(metrics.open.load(Ordering::Relaxed), 1);
    cancel.cancel();
    task.await.unwrap();
}

#[tokio::test]
async fn background_worker_finishes_existing_job() {
    let (_container, pool) = setup().await;
    let author = user(&pool).await;
    job(&pool, author).await;
    let metrics = Arc::new(TestMetrics::default());
    let worker = make_worker(
        pool.clone(),
        PgRemovalMatching::new(pool.clone()),
        metrics.clone(),
    );
    let cancel = CancellationToken::new();
    let task = tokio::spawn(worker.run(cancel.clone()));
    tokio::time::timeout(
        std::time::Duration::from_secs(30),
        metrics.updated.notified(),
    )
    .await
    .unwrap();
    let finished: bool =
        sqlx::query_scalar("SELECT finished_at IS NOT NULL FROM deletion_jobs WHERE user_id=$1")
            .bind(author.0)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert!(finished);
    cancel.cancel();
    task.await.unwrap();
}
