#![allow(clippy::unwrap_used, clippy::expect_used)]
mod common;
#[path = "common/races.rs"]
mod races;

use relay_domain::{ClientMessageId, ConversationId, DeviceId, EventSeq, SequenceNumber, UserId};
use relay_server::{
    config::DatabaseConfig,
    infrastructure::postgres::{
        self, PgUnitOfWork,
        conversations::PgConversationRepository,
        messaging::PgMessageRepository,
        outbox::PgOutboxWriter,
        ports::{PgMessagingPorts, PgReceiptsPorts},
        sync::PgSyncRepository,
        users::PgUserRepository,
    },
    modules::{
        conversations::{ContactStopReason, ContactStopsService, ConversationsError},
        deletion::{ChatCleanupService, CleanupError},
        messaging::{
            ContentType, MessageBody, MessageRepository, MessagingError, MessagingService,
            SendCommand,
        },
        receipts::ReceiptsService,
        sync::{EventType, SyncService},
        uow::UnitOfWork,
        users::UserService,
    },
};
use sqlx::PgPool;
use testcontainers_modules::{
    postgres::Postgres,
    testcontainers::{ContainerAsync, ImageExt, runners::AsyncRunner},
};
use uuid::Uuid;

type Cleanup = ChatCleanupService<
    PgUnitOfWork,
    PgConversationRepository,
    PgMessageRepository,
    PgUserRepository,
    PgSyncRepository,
    PgOutboxWriter,
>;

struct World {
    _container: ContainerAsync<Postgres>,
    pool: PgPool,
}
impl World {
    async fn new() -> Self {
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
            DatabaseConfig::from_env(|k| (k == "RELAY_DATABASE_URL").then(|| url.clone())).unwrap();
        let pool = postgres::connect_pool(&config).await.unwrap();
        postgres::run_migrations(&pool).await.unwrap();
        Self {
            _container: container,
            pool,
        }
    }
    fn cleanup(&self) -> Cleanup {
        ChatCleanupService::new(
            PgUnitOfWork::new(self.pool.clone()),
            PgConversationRepository,
            PgMessageRepository,
            PgUserRepository::new(self.pool.clone()),
            PgSyncRepository,
            PgOutboxWriter,
        )
    }
    async fn person(&self) -> (UserId, DeviceId) {
        let user = UserId(Uuid::now_v7());
        let device = DeviceId(Uuid::now_v7());
        let name = format!("u{}", &user.0.simple().to_string()[1..]);
        sqlx::query("INSERT INTO users (id, handle, email, password_hash, email_verified_at) VALUES ($1,$2,$3,'hash',now())").bind(user.0).bind(&name).bind(format!("{name}@example.com")).execute(&self.pool).await.unwrap();
        sqlx::query("INSERT INTO devices (id,user_id,platform) VALUES ($1,$2,'android')")
            .bind(device.0)
            .bind(user.0)
            .execute(&self.pool)
            .await
            .unwrap();
        (user, device)
    }
    async fn chat(&self, a: UserId, b: UserId) -> ConversationId {
        let chat = ConversationId(Uuid::now_v7());
        sqlx::query("INSERT INTO conversations (id,kind,direct_key) VALUES ($1,'direct',$2)")
            .bind(chat.0)
            .bind(chat.0.to_string())
            .execute(&self.pool)
            .await
            .unwrap();
        sqlx::query("INSERT INTO conversation_counters (conversation_id) VALUES ($1)")
            .bind(chat.0)
            .execute(&self.pool)
            .await
            .unwrap();
        sqlx::query(
            "INSERT INTO conversation_members (conversation_id,user_id) VALUES ($1,$2),($1,$3)",
        )
        .bind(chat.0)
        .bind(a.0)
        .bind(b.0)
        .execute(&self.pool)
        .await
        .unwrap();
        chat
    }
    async fn send(&self, p: (UserId, DeviceId), chat: ConversationId) {
        MessagingService::new(PgMessagingPorts::new(self.pool.clone()))
            .send(
                p.0,
                p.1,
                SendCommand {
                    conversation_id: chat,
                    client_message_id: ClientMessageId(Uuid::now_v7()),
                    content_type: ContentType::TextPlain,
                    body: MessageBody::new("hello".into()).unwrap(),
                },
            )
            .await
            .unwrap();
    }
    async fn count(&self, sql: &'static str, id: Uuid) -> i64 {
        sqlx::query_scalar(sql)
            .bind(id)
            .fetch_one(&self.pool)
            .await
            .unwrap()
    }
}

#[tokio::test]
async fn batches_resume_once_and_sync() {
    let w = World::new().await;
    let a = w.person().await;
    let b = w.person().await;
    let chat = w.chat(a.0, b.0).await;
    for _ in 0..3 {
        w.send(a, chat).await;
    }
    w.send(b, chat).await;
    common::delete_user(&w.pool, a.0).await.unwrap();
    let before: i64 = w
        .count(
            "SELECT last_event_seq FROM user_event_counters WHERE user_id=$1",
            b.0.0,
        )
        .await;
    let wakes = w
        .count("SELECT count(*) FROM outbox_events WHERE user_id=$1", b.0.0)
        .await;
    assert!(w.cleanup().clean_chat(a.0, chat, 1).await.unwrap());
    assert!(w.cleanup().clean_chat(a.0, chat, 1).await.unwrap());
    assert!(!w.cleanup().clean_chat(a.0, chat, 1).await.unwrap());
    assert!(!w.cleanup().clean_chat(a.0, chat, 1).await.unwrap());
    assert_eq!(w.count("SELECT count(*) FROM messages WHERE sender_id=$1 AND parked_at IS NOT NULL AND sender_device_id IS NULL AND body=convert_to('hello','UTF8')",a.0.0).await,3);
    assert_eq!(w.count("SELECT count(*) FROM messages WHERE sender_id=$1 AND parked_at IS NULL AND sender_device_id IS NOT NULL AND body=convert_to('hello','UTF8')",b.0.0).await,1);
    assert_eq!(
        w.count(
            "SELECT count(*) FROM user_events WHERE user_id=$1 AND event_type='message.parked'",
            b.0.0
        )
        .await,
        1
    );
    assert_eq!(
        w.count("SELECT count(*) FROM outbox_events WHERE user_id=$1", b.0.0)
            .await,
        wakes + 1
    );
    assert_eq!(
        w.count(
            "SELECT last_event_seq FROM user_event_counters WHERE user_id=$1",
            b.0.0
        )
        .await,
        before + 1
    );
    let page = SyncService::new(PgUnitOfWork::new(w.pool.clone()), PgSyncRepository)
        .page(b.0, EventSeq(before as u64), 10)
        .await
        .unwrap();
    assert_eq!(page.events.len(), 1);
    let e = &page.events[0];
    assert_eq!(e.event_type, EventType::MessageParked);
    assert_eq!(e.actor_id, Some(a.0));
    assert_eq!(e.message_id, None);
    assert_eq!(e.sequence_number, Some(SequenceNumber(4)));
    let uow = PgUnitOfWork::new(w.pool.clone());
    let mut tx = uow.begin().await.unwrap();
    let history = PgMessageRepository
        .history(&mut tx, chat, None, 20)
        .await
        .unwrap();
    assert!(
        history
            .messages
            .iter()
            .filter(|m| m.sender_id == a.0)
            .all(|m| m.body.as_str().is_empty())
    );
    assert_eq!(
        history
            .messages
            .iter()
            .find(|m| m.sender_id == b.0)
            .unwrap()
            .body
            .as_str(),
        "hello"
    );
}

#[tokio::test]
async fn rollback_last_batch_and_refusals() {
    let w = World::new().await;
    let a = w.person().await;
    let b = w.person().await;
    let outsider = w.person().await;
    let chat = w.chat(a.0, b.0).await;
    w.send(a, chat).await;
    assert_eq!(
        w.cleanup().clean_chat(a.0, chat, 5).await,
        Err(CleanupError::AuthorNotDeleted)
    );
    common::delete_user(&w.pool, a.0).await.unwrap();
    common::delete_user(&w.pool, outsider.0).await.unwrap();
    assert_eq!(
        w.cleanup().clean_chat(outsider.0, chat, 5).await,
        Err(CleanupError::NotMember)
    );
    assert_eq!(
        w.cleanup()
            .clean_chat(a.0, ConversationId(Uuid::now_v7()), 5)
            .await,
        Err(CleanupError::NotMember)
    );
    sqlx::raw_sql("CREATE FUNCTION fail_wake() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN RAISE EXCEPTION 'test'; END $$; CREATE TRIGGER fail_wake BEFORE INSERT ON outbox_events FOR EACH ROW EXECUTE FUNCTION fail_wake()").execute(&w.pool).await.unwrap();
    assert!(w.cleanup().clean_chat(a.0, chat, 5).await.is_err());
    assert_eq!(
        w.count(
            "SELECT count(*) FROM messages WHERE sender_id=$1 AND parked_at IS NOT NULL",
            a.0.0
        )
        .await,
        0
    );
    assert_eq!(
        w.count(
            "SELECT count(*) FROM user_events WHERE user_id=$1 AND event_type='message.parked'",
            b.0.0
        )
        .await,
        0
    );
    sqlx::raw_sql("DROP TRIGGER fail_wake ON outbox_events; DROP FUNCTION fail_wake()")
        .execute(&w.pool)
        .await
        .unwrap();
    assert!(!w.cleanup().clean_chat(a.0, chat, 5).await.unwrap());
}

#[tokio::test]
async fn pages_include_empty_and_skip_finished_and_deleted_peers() {
    let w = World::new().await;
    let a = w.person().await;
    let b = w.person().await;
    let c = w.person().await;
    let mut chats = vec![
        w.chat(a.0, b.0).await,
        w.chat(a.0, b.0).await,
        w.chat(a.0, c.0).await,
    ];
    chats.sort_by_key(|id| id.0);
    common::delete_user(&w.pool, a.0).await.unwrap();
    let first = w.cleanup().next_chats(a.0, None, 1).await.unwrap();
    assert_eq!(first, vec![chats[0]]);
    let rest = w
        .cleanup()
        .next_chats(a.0, Some(first[0]), 5)
        .await
        .unwrap();
    assert_eq!(rest, chats[1..]);
    for chat in &chats {
        assert!(!w.cleanup().clean_chat(a.0, *chat, 3).await.unwrap());
    }
    assert_eq!(w.count("SELECT count(*) FROM user_events WHERE user_id=$1 AND event_type='message.parked' AND sequence_number IS NULL",b.0.0).await,2);
    assert!(
        w.cleanup()
            .next_chats(a.0, None, 5)
            .await
            .unwrap()
            .is_empty()
    );
    let deleted_chat = w.chat(a.0, c.0).await;
    common::delete_user(&w.pool, c.0).await.unwrap();
    assert!(
        !w.cleanup()
            .next_chats(a.0, None, 5)
            .await
            .unwrap()
            .contains(&deleted_chat)
    );
    let fresh = w.person().await;
    let empty = w.chat(a.0, fresh.0).await;
    common::delete_user(&w.pool, fresh.0).await.unwrap();
    assert!(!w.cleanup().clean_chat(a.0, empty, 3).await.unwrap());
    assert_eq!(
        w.count(
            "SELECT count(*) FROM user_event_counters WHERE user_id=$1",
            fresh.0.0
        )
        .await,
        0
    );
}

#[tokio::test]
async fn single_message_event_does_not_complete_whole_author_notice() {
    let w = World::new().await;
    let a = w.person().await;
    let b = w.person().await;
    let chat = w.chat(a.0, b.0).await;
    w.send(a, chat).await;
    common::delete_user(&w.pool, a.0).await.unwrap();
    sqlx::query(
        "UPDATE user_event_counters SET last_event_seq = last_event_seq + 1 WHERE user_id = $1",
    )
    .bind(b.0.0)
    .execute(&w.pool)
    .await
    .unwrap();
    sqlx::query("INSERT INTO user_events (user_id, event_seq, event_type, conversation_id, message_id, sequence_number, actor_id) SELECT $1, last_event_seq, 'message.parked', $2, (SELECT id FROM messages WHERE conversation_id = $2 LIMIT 1), 1, $3 FROM user_event_counters WHERE user_id = $1")
        .bind(b.0.0).bind(chat.0).bind(a.0.0).execute(&w.pool).await.unwrap();
    sqlx::query("UPDATE messages SET parked_at=now(), sender_device_id=NULL WHERE sender_id=$1")
        .bind(a.0.0)
        .execute(&w.pool)
        .await
        .unwrap();
    assert_eq!(
        w.cleanup().next_chats(a.0, None, 5).await.unwrap(),
        vec![chat]
    );
    assert!(!w.cleanup().clean_chat(a.0, chat, 5).await.unwrap());
    assert!(
        w.cleanup()
            .next_chats(a.0, None, 5)
            .await
            .unwrap()
            .is_empty()
    );
    assert_eq!(w.count("SELECT count(*) FROM user_events WHERE user_id=$1 AND event_type='message.parked' AND message_id IS NULL", b.0.0).await, 1);
}

#[tokio::test]
async fn cleanup_overlaps_other_operations() {
    for (opponent, cleanup_first) in [
        ("cleanup", true),
        ("cleanup", false),
        ("read", true),
        ("read", false),
        ("send", true),
        ("block", true),
    ] {
        let w = World::new().await;
        let a = w.person().await;
        let b = w.person().await;
        let chat = w.chat(a.0, b.0).await;
        w.send(a, chat).await;
        if opponent == "cleanup" {
            w.send(b, chat).await;
        }
        common::delete_user(&w.pool, a.0).await.unwrap();
        if opponent == "cleanup" {
            common::delete_user(&w.pool, b.0).await.unwrap();
        }
        let (table, condition) = if cleanup_first {
            ("messages", format!("NEW.sender_id = '{}'::uuid", a.0.0))
        } else if opponent == "cleanup" {
            ("messages", format!("NEW.sender_id = '{}'::uuid", b.0.0))
        } else {
            (
                "conversation_members",
                format!("NEW.user_id = '{}'::uuid", b.0.0),
            )
        };
        races::pause_after(&w.pool, "UPDATE", table, &condition).await;
        let barrier = races::hold_advisory(&w.pool).await;
        let cleanup = w.cleanup();
        let pool = w.pool.clone();
        let run_cleanup = async move {
            assert!(!cleanup.clean_chat(a.0, chat, 5).await.unwrap());
        };
        let run_opponent = async move {
            match opponent {
                "cleanup" => {
                    let service = ChatCleanupService::new(
                        PgUnitOfWork::new(pool.clone()),
                        PgConversationRepository,
                        PgMessageRepository,
                        PgUserRepository::new(pool.clone()),
                        PgSyncRepository,
                        PgOutboxWriter,
                    );
                    assert!(!service.clean_chat(b.0, chat, 5).await.unwrap());
                }
                "read" => {
                    ReceiptsService::new(PgReceiptsPorts::new(pool.clone()))
                        .mark_read(b.0, b.1, chat, SequenceNumber(1))
                        .await
                        .unwrap();
                }
                "send" => {
                    let result = MessagingService::new(PgMessagingPorts::new(pool.clone()))
                        .send(
                            b.0,
                            b.1,
                            SendCommand {
                                conversation_id: chat,
                                client_message_id: ClientMessageId(Uuid::now_v7()),
                                content_type: ContentType::TextPlain,
                                body: MessageBody::new("hello".into()).unwrap(),
                            },
                        )
                        .await;
                    assert_eq!(result.unwrap_err(), MessagingError::NotFound);
                }
                "block" => {
                    let uow = PgUnitOfWork::new(pool.clone());
                    let service = ContactStopsService::new(
                        uow.clone(),
                        PgConversationRepository,
                        UserService::new(PgUserRepository::new(pool.clone())),
                        SyncService::new(uow, PgSyncRepository),
                        PgOutboxWriter,
                    );
                    assert_eq!(
                        service.create(b.0, a.0, ContactStopReason::Block).await,
                        Err(ConversationsError::NotFound)
                    );
                }
                _ => unreachable!(),
            }
        };
        let (first, second) = if cleanup_first {
            let first = tokio::spawn(run_cleanup);
            races::wait_for_wait_event_count(&w.pool, "advisory", 1).await;
            let second = tokio::spawn(run_opponent);
            (first, second)
        } else {
            let first = tokio::spawn(run_opponent);
            races::wait_for_wait_event_count(&w.pool, "advisory", 1).await;
            let second = tokio::spawn(run_cleanup);
            (first, second)
        };
        if opponent == "read" {
            races::wait_for_wait_event_count(&w.pool, "transactionid", 1).await;
        } else {
            races::wait_for_wait_event_count(&w.pool, "advisory", 2).await;
        }
        barrier.commit().await.unwrap();
        tokio::time::timeout(std::time::Duration::from_secs(60), async {
            first.await.unwrap();
            second.await.unwrap();
        })
        .await
        .expect("contending operations must finish");
        assert_eq!(races::deadlock_count(&w.pool).await, 0);
        assert_eq!(w.count("SELECT count(*) FROM messages WHERE sender_id=$1 AND parked_at IS NOT NULL AND sender_device_id IS NULL", a.0.0).await, 1);
        if opponent == "cleanup" {
            assert_eq!(w.count("SELECT count(*) FROM messages WHERE sender_id=$1 AND parked_at IS NOT NULL AND sender_device_id IS NULL", b.0.0).await, 1);
        }
        assert_eq!(
            w.count(
                "SELECT count(*) FROM user_events WHERE user_id=$1 AND event_type='message.parked'",
                a.0.0
            )
            .await,
            0
        );
        let notices = if opponent == "cleanup" { 0 } else { 1 };
        assert_eq!(w.count("SELECT count(*) FROM user_events WHERE user_id=$1 AND event_type='message.parked' AND message_id IS NULL", b.0.0).await, notices);
        let gaps: i64 = sqlx::query_scalar("SELECT count(*) FROM (SELECT event_seq, row_number() OVER (ORDER BY event_seq) AS n FROM user_events WHERE user_id=$1) e WHERE event_seq <> n")
            .bind(b.0.0).fetch_one(&w.pool).await.unwrap();
        assert_eq!(gaps, 0);
    }
}
