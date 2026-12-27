#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Introduction reporting, contact-stop integration, lock order, and CLI retention tests
//! (`ADR-063`, `ADR-065`, `ADR-069`, `BE-006`).
//! Every concurrency wait uses `pg_locks` and `tokio::time::timeout` (no wall-clock sleeps).

#[path = "common/database.rs"]
mod database;

mod common;

use relay_domain::{
    ClientMessageId, ConversationId, DeviceId, EventSeq, SequenceNumber, UserId, UuidV7Generator,
};
use relay_server::{
    config::{DatabaseConfig, MatchingAccess},
    infrastructure::postgres::{
        self, PgTx, PgUnitOfWork, conversations::PgConversationRepository, outbox::PgOutboxWriter,
        ports::PgMessagingPorts, ports::PgReceiptsPorts, sync::PgSyncRepository,
        taste::PgTasteRepository, taste_introductions::PgIntroductionRepository,
        taste_rounds::PgRoundRepository, users::PgUserRepository,
    },
    modules::{
        conversations::{
            ContactStopReason::Block, ContactStopRepository, ContactStopsService,
            ConversationRepository, ConversationsError, ConversationsService,
        },
        messaging::{ContentType, MessageBody, MessagingError, MessagingService, SendCommand},
        receipts::ReceiptsService,
        sync::SyncService,
        taste::{
            IntroductionService, KEPT_DAYS, ReportAdmin, ReportReason, ReportService, TasteError,
            TastePruner, TasteRemoval,
            rounds::{Reservation, ReserveResult, RoundRepository},
        },
        uow::EligibilityBarrier,
        users::UserService,
    },
    taste_engine::round::Round,
};
use sqlx::{AssertSqlSafe, PgPool};
use std::{
    future::Future,
    io::Read,
    process::{Command, Output, Stdio},
    sync::Arc,
    time::Duration,
};

use tokio::task::JoinHandle;
use uuid::Uuid;

const STOP_WRITTEN: i64 = 781;
const REPORT_WRITTEN: i64 = 782;
const MATCH_WRITTEN: i64 = 783;
const TRIGGERS: &str = "
    CREATE FUNCTION pause_report_test() RETURNS trigger LANGUAGE plpgsql AS $$
    BEGIN PERFORM pg_advisory_xact_lock_shared(TG_ARGV[0]::bigint); RETURN NULL; END $$;
    CREATE TRIGGER pause_stop AFTER INSERT OR DELETE ON contact_stops
        FOR EACH ROW EXECUTE FUNCTION pause_report_test(781);
    CREATE TRIGGER pause_report AFTER INSERT ON taste_reports
        FOR EACH ROW EXECUTE FUNCTION pause_report_test(782);
    CREATE TRIGGER pause_match AFTER INSERT ON taste_matches
        FOR EACH ROW EXECUTE FUNCTION pause_report_test(783);";

const PAUSED: &str = "SELECT EXISTS (SELECT 1 FROM (SELECT * FROM pg_locks WHERE pid IN (SELECT pid FROM pg_stat_activity WHERE datname = current_database())) AS scoped_locks WHERE locktype = 'advisory'
    AND NOT granted AND classid = 0 AND objid::bigint = $1::text::bigint)";
const PAIR_LOCK: &str = "SELECT EXISTS (SELECT 1 FROM (SELECT * FROM pg_locks WHERE pid IN (SELECT pid FROM pg_stat_activity WHERE datname = current_database())) AS scoped_locks WHERE locktype = 'advisory'
    AND classid::bigint >> 16 = 21068 AND granted = $1::text::boolean)";
const BARRIER_WAIT: &str = "SELECT EXISTS (SELECT 1 FROM (SELECT * FROM pg_locks WHERE pid IN (SELECT pid FROM pg_stat_activity WHERE datname = current_database())) AS scoped_locks WHERE locktype = 'advisory'
    AND classid::bigint >> 16 = 21069 AND NOT granted AND mode = $1::text)";
const BARRIER_HELD: &str = "SELECT EXISTS (SELECT 1 FROM (SELECT * FROM pg_locks WHERE pid IN (SELECT pid FROM pg_stat_activity WHERE datname = current_database())) AS scoped_locks WHERE locktype = 'advisory'
    AND classid::bigint >> 16 = 21069 AND granted AND mode = $1::text)";
const WAITS_FOR_ROW: &str = "SELECT EXISTS (
    SELECT 1 FROM (SELECT * FROM pg_locks WHERE pid IN (SELECT pid FROM pg_stat_activity WHERE datname = current_database())) waiting JOIN (SELECT * FROM pg_locks WHERE pid IN (SELECT pid FROM pg_stat_activity WHERE datname = current_database())) queued USING (pid)
    WHERE waiting.locktype = 'transactionid' AND NOT waiting.granted
      AND queued.locktype = 'tuple' AND queued.granted AND queued.relation = $1::text::regclass)";

#[derive(Clone, Copy)]
struct Person(UserId, DeviceId);

type PgStops = ContactStopsService<
    PgUnitOfWork,
    PgConversationRepository,
    PgUserRepository,
    PgSyncRepository,
    PgOutboxWriter,
>;

type PgRounds = PgRoundRepository<UuidV7Generator>;

type PgReports = ReportService<
    PgUnitOfWork,
    PgTasteRepository,
    PgConversationRepository,
    Arc<PgStops>,
    UuidV7Generator,
>;

#[derive(Clone)]
struct World {
    url: String,
    pool: PgPool,
    stops: Arc<PgStops>,
    reports: Arc<PgReports>,
    reports_off: Arc<PgReports>,
    receipts: Arc<ReceiptsService<PgReceiptsPorts>>,
    next_round: Arc<std::sync::atomic::AtomicI64>,
}

impl World {
    async fn start(with_triggers: bool) -> (database::Guard, Self) {
        let (container, url) = database::start().await;
        let cfg =
            DatabaseConfig::from_env(|k| (k == "RELAY_DATABASE_URL").then(|| url.clone())).unwrap();
        let pool = postgres::connect_pool(&cfg).await.unwrap();
        postgres::run_migrations(&pool).await.unwrap();
        if with_triggers {
            sqlx::raw_sql(TRIGGERS).execute(&pool).await.unwrap();
        }
        let uow = PgUnitOfWork::new(pool.clone());
        let stops = Arc::new(ContactStopsService::new(
            uow.clone(),
            PgConversationRepository,
            UserService::new(PgUserRepository::new(pool.clone())),
            SyncService::new(uow.clone(), PgSyncRepository),
            PgOutboxWriter,
        ));
        let reports = Arc::new(ReportService::new(
            uow.clone(),
            PgTasteRepository,
            PgConversationRepository,
            Arc::clone(&stops),
            UuidV7Generator,
            true,
        ));
        let reports_off = Arc::new(ReportService::new(
            uow,
            PgTasteRepository,
            PgConversationRepository,
            Arc::clone(&stops),
            UuidV7Generator,
            false,
        ));
        let receipts = Arc::new(ReceiptsService::new(PgReceiptsPorts::new(pool.clone())));
        let world = Self {
            url,
            pool,
            stops,
            reports,
            reports_off,
            receipts,
            next_round: Arc::new(std::sync::atomic::AtomicI64::new(1)),
        };
        (container, world)
    }

    async fn people<const N: usize>(&self) -> [Person; N] {
        let mut people = [(); N].map(|()| Person(UserId(Uuid::now_v7()), DeviceId(Uuid::now_v7())));
        people.sort_by_key(|p| p.0.0);
        for Person(user, device) in people {
            let suffix = &user.0.simple().to_string()[4..];
            sqlx::raw_sql(AssertSqlSafe(format!(
                "INSERT INTO users (id, handle, email, email_verified_at, password_hash)
                 VALUES ('{user}', 'u{suffix}', 'u{suffix}@example.test', now(), 'hash');
                 INSERT INTO devices (id, user_id, platform) VALUES ('{device}', '{user}', 'android');"
            )))
            .execute(&self.pool)
            .await
            .unwrap();
        }
        people
    }

    /// Creates confirmed adult answers, open memberships, a completed round, and an introduction.
    async fn introduction(&self, a: Person, b: Person, closed: bool) -> (Uuid, Uuid, Uuid) {
        let (first, second) = if a.0.0 < b.0.0 { (a, b) } else { (b, a) };
        let mem_a = self.ensure_membership(first, "first").await;
        let mem_b = self.ensure_membership(second, "second").await;
        let round = self
            .next_round
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let intro_id = Uuid::now_v7();
        let offset = if closed {
            "- interval '200 hours'"
        } else {
            "+ interval '0 seconds'"
        };
        sqlx::raw_sql(AssertSqlSafe(format!(
            "INSERT INTO taste_rounds (number, seed, engine_version, trial, state, fence, created_at, completed_at, closes_at)
             VALUES ({round}, 1, 'v1', false, 'completed', 0, now() {offset}, now() {offset}, now() {offset} + interval '144 hours');
             INSERT INTO taste_introductions (id, round_number, user_a, user_b, membership_a, membership_b, created_at, closes_at)
             VALUES ('{intro_id}', {round}, '{ua}', '{ub}', '{mem_a}', '{mem_b}', now() {offset}, now() {offset} + interval '144 hours');
             INSERT INTO taste_introduction_sides (introduction_id, round_number, membership_id, user_id, other_user_id, other_nickname)
             VALUES
               ('{intro_id}', {round}, '{mem_a}', '{ua}', '{ub}', 'second'),
               ('{intro_id}', {round}, '{mem_b}', '{ub}', '{ua}', 'first');",
            ua = first.0,
            ub = second.0,
        )))
        .execute(&self.pool)
        .await
        .unwrap();
        (intro_id, mem_a, mem_b)
    }

    async fn ensure_membership(&self, person: Person, nickname: &str) -> Uuid {
        let existing: Option<Uuid> = sqlx::query_scalar(
            "SELECT id FROM taste_memberships WHERE user_id = $1 AND left_at IS NULL",
        )
        .bind(person.0.0)
        .fetch_optional(&self.pool)
        .await
        .unwrap();
        if let Some(id) = existing {
            return id;
        }
        let mem_id = Uuid::now_v7();
        sqlx::query(
            "INSERT INTO taste_adult_answers (user_id, answer, answered_at)
             VALUES ($1, 'confirmed', now()) ON CONFLICT (user_id) DO NOTHING",
        )
        .bind(person.0.0)
        .execute(&self.pool)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO taste_memberships
             (id, user_id, nickname, city, language, intent, humour_tags, consent_version, consented_at, introductions_enabled, paused, generation, joined_at)
             VALUES ($1, $2, $3, 'City', 'en', 'open', ARRAY[]::text[], '1', now(), true, false, 0, now())",
        )
        .bind(mem_id)
        .bind(person.0.0)
        .bind(nickname)
        .execute(&self.pool)
        .await
        .unwrap();
        mem_id
    }

    /// Lets only `a` and `b` join rounds; both like the same 20 cards.
    async fn owners(&self, a: Person, b: Person) -> (MatchingAccess, Arc<PgRounds>) {
        let members = [
            self.ensure_membership(a, "first").await,
            self.ensure_membership(b, "second").await,
        ];
        sqlx::raw_sql(
            "INSERT INTO taste_cards (id, position, language, description, picture_hash, rights_record)
             SELECT gen_random_uuid(), n, 'en', 'card', '\\x00', 'test' FROM generate_series(1, 20) n
             ON CONFLICT DO NOTHING",
        )
        .execute(&self.pool)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO taste_answers (membership_id, card_id, answer, answered_at)
             SELECT m, c.id, 'like', now() FROM taste_cards c, unnest($1::uuid[]) m",
        )
        .bind(members)
        .execute(&self.pool)
        .await
        .unwrap();
        let own = format!("{},{}", a.0.0, b.0.0);
        let access = MatchingAccess::from_env(|key| match key {
            "RELAY_MATCHING" => Some("true".into()),
            "RELAY_MATCHING_OWN_ACCOUNTS" => Some(own.clone()),
            _ => None,
        })
        .unwrap();
        let rounds = PgRoundRepository::new(self.pool.clone(), access.clone(), UuidV7Generator);
        (access, Arc::new(rounds))
    }

    async fn introductions_of_round(&self, number: i64) -> i64 {
        sqlx::query_scalar("SELECT count(*) FROM taste_introductions WHERE round_number = $1")
            .bind(number)
            .fetch_one(&self.pool)
            .await
            .unwrap()
    }

    async fn chat(&self, me: Person, peer: Person) -> ConversationId {
        let uow = PgUnitOfWork::new(self.pool.clone());
        let chats = ConversationsService::new(uow, PgConversationRepository, UuidV7Generator);
        let (chat, _) = chats
            .open_direct(
                me.0,
                peer.0,
                &UserService::new(PgUserRepository::new(self.pool.clone())),
            )
            .await
            .unwrap();
        self.send(peer, chat.id, 3).await.unwrap();
        self.ack(me).await;
        self.read(me, chat.id, 2).await;
        self.send(peer, chat.id, 2).await.unwrap();
        chat.id
    }

    async fn send(
        &self,
        from: Person,
        conversation_id: ConversationId,
        count: usize,
    ) -> Result<(), MessagingError> {
        let messaging = MessagingService::new(PgMessagingPorts::new(self.pool.clone()));
        for _ in 0..count {
            messaging
                .send(
                    from.0,
                    from.1,
                    SendCommand {
                        conversation_id,
                        client_message_id: ClientMessageId(Uuid::now_v7()),
                        content_type: ContentType::TextPlain,
                        body: MessageBody::new("hello".into()).unwrap(),
                    },
                )
                .await?;
        }
        Ok(())
    }

    async fn ack(&self, me: Person) {
        let head: i64 =
            sqlx::query_scalar("SELECT last_event_seq FROM user_event_counters WHERE user_id = $1")
                .bind(me.0.0)
                .fetch_one(&self.pool)
                .await
                .unwrap();
        self.receipts
            .ack_cursor(me.0, me.1, EventSeq(head.try_into().unwrap()))
            .await
            .unwrap();
    }

    async fn read(&self, me: Person, chat: ConversationId, seq: u64) {
        assert!(
            self.receipts
                .mark_read(me.0, me.1, chat, SequenceNumber(seq))
                .await
                .unwrap()
                .advanced
        );
    }

    async fn hold(&self, key: i64) -> PgTx {
        let mut tx = self.pool.begin().await.unwrap();
        sqlx::query("SELECT pg_advisory_xact_lock($1)")
            .bind(key)
            .execute(&mut *tx)
            .await
            .unwrap();
        tx
    }

    async fn until(&self, condition: &'static str, arg: impl ToString) {
        let arg = arg.to_string();
        bounded(async {
            while !sqlx::query_scalar::<_, bool>(condition)
                .bind(&arg)
                .fetch_one(&self.pool)
                .await
                .unwrap()
            {
                tokio::task::yield_now().await;
            }
        })
        .await;
    }

    async fn stop_count(&self, from: Person, to: Person) -> i64 {
        sqlx::query_scalar(
            "SELECT count(*) FROM contact_stops WHERE from_user = $1 AND to_user = $2 AND reason = 'block'",
        )
        .bind(from.0.0)
        .bind(to.0.0)
        .fetch_one(&self.pool)
        .await
        .unwrap()
    }

    async fn wake_count(&self, user: Person) -> i64 {
        sqlx::query_scalar(
            "SELECT count(*) FROM outbox_events WHERE topic = 'wake' AND user_id = $1",
        )
        .bind(user.0.0)
        .fetch_one(&self.pool)
        .await
        .unwrap()
    }

    async fn contact_changed_events(&self, owner: Person) -> Vec<Option<Uuid>> {
        sqlx::query_scalar(
            "SELECT conversation_id FROM user_events WHERE user_id = $1 AND event_type = 'contact.changed' ORDER BY event_seq",
        )
        .bind(owner.0.0)
        .fetch_all(&self.pool)
        .await
        .unwrap()
    }
}

async fn bounded<T>(work: impl Future<Output = T>) -> T {
    tokio::time::timeout(Duration::from_secs(60), work)
        .await
        .expect("must not hang")
}

async fn command(url: &str, args: &[&str]) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_relay-server"))
        .arg("matching-reports")
        .args(args)
        .env("RELAY_DATABASE_URL", url)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdout = child.stdout.take().unwrap();
    let mut stderr = child.stderr.take().unwrap();
    let out = std::thread::spawn(move || {
        let mut bytes = Vec::new();
        stdout.read_to_end(&mut bytes).unwrap();
        bytes
    });
    let err = std::thread::spawn(move || {
        let mut bytes = Vec::new();
        stderr.read_to_end(&mut bytes).unwrap();
        bytes
    });
    let status = tokio::time::timeout(Duration::from_secs(60), async {
        loop {
            if let Some(status) = child.try_wait().unwrap() {
                break status;
            }
            tokio::task::yield_now().await;
        }
    })
    .await;
    if status.is_err() {
        let _ = child.kill();
        child.wait().unwrap();
    }
    let stdout = out.join().unwrap();
    let stderr = err.join().unwrap();
    Output {
        status: status.expect("command must not hang"),
        stdout,
        stderr,
    }
}

async fn computed(rounds: &PgRounds, number: i64) -> (Reservation, Round) {
    let reserved = rounds
        .reserve(number, false, Ok(42), Uuid::now_v7())
        .await
        .unwrap();
    let ReserveResult::Reserved(reservation) = reserved else {
        panic!("the round is already completed")
    };
    let round = reservation
        .snapshot
        .compute(reservation.seed, false)
        .unwrap();
    (reservation, round)
}

async fn done<T>(task: JoinHandle<T>) -> T {
    bounded(task).await.unwrap()
}

macro_rules! spawn {
    ($world:expr, $w:ident => $work:expr) => {{
        let $w = $world.clone();
        tokio::spawn(async move { $work.await })
    }};
}

/// Simulates S4 `IntroductionService::reply` mutual-interest match in ADR-065 / CONTRACT lock order.
async fn simulated_reply_match(
    world: &World,
    caller: Person,
    peer: Person,
    intro: Uuid,
    pause_before_commit: Option<i64>,
) -> bool {
    let mut tx = world.pool.begin().await.unwrap();
    PgConversationRepository.lock_shared(&mut tx).await.unwrap();
    PgConversationRepository
        .lock_pair(&mut tx, caller.0, peer.0)
        .await
        .unwrap();
    let users = UserService::new(PgUserRepository::new(world.pool.clone()));
    let mut ordered = [caller.0, peer.0];
    ordered.sort_unstable_by_key(|u| u.0);
    for u in ordered {
        assert!(users.lock_active(&mut tx, u).await.unwrap().is_some());
    }
    let stops = PgConversationRepository
        .stops_between(&mut tx, caller.0, peer.0)
        .await
        .unwrap();
    if !stops.is_empty() {
        tx.commit().await.unwrap();
        return false;
    }
    sqlx::query(
        "UPDATE taste_introduction_sides SET reply = 'interested' WHERE introduction_id = $1 AND user_id = $2",
    )
    .bind(intro)
    .bind(caller.0.0)
    .execute(&mut *tx)
    .await
    .unwrap();
    let key = relay_server::modules::conversations::DirectKey::new(caller.0, peer.0).unwrap();
    let chat = match PgConversationRepository
        .find_direct(&mut tx, &key)
        .await
        .unwrap()
    {
        Some(existing) => existing,
        None => PgConversationRepository
            .create_direct(
                &mut tx,
                ConversationId(Uuid::now_v7()),
                &key,
                ordered[0],
                ordered[1],
            )
            .await
            .unwrap(),
    };
    sqlx::query(
        "INSERT INTO taste_matches (user_a, user_b, conversation_id, created_at)
         VALUES ($1, $2, $3, now()) ON CONFLICT DO NOTHING",
    )
    .bind(ordered[0].0)
    .bind(ordered[1].0)
    .bind(chat.id.0)
    .execute(&mut *tx)
    .await
    .unwrap();
    if let Some(key) = pause_before_commit {
        sqlx::query("SELECT pg_advisory_xact_lock_shared($1)")
            .bind(key)
            .execute(&mut *tx)
            .await
            .unwrap();
    }
    tx.commit().await.unwrap();
    true
}

#[tokio::test]
async fn report_creates_stop_event_wake_across_open_closed_and_matched_introductions() {
    let (_c, world) = World::start(false).await;
    let [alice, bob, carol, dave, eve, frank] = world.people().await;

    // 1. Chatless open introduction.
    let (open_intro, _, _) = world.introduction(alice, bob, false).await;
    world
        .reports
        .report(alice.0, open_intro, ReportReason::Harassment)
        .await
        .unwrap();
    assert_eq!(world.stop_count(alice, bob).await, 1);
    assert_eq!(world.stop_count(bob, alice).await, 0);
    assert!(world.contact_changed_events(alice).await.is_empty());
    let hidden = world.stops.blocked_people(alice.0, 50, None).await.unwrap();
    assert_eq!(hidden.people.len(), 1);
    assert_eq!(hidden.people[0].user_id, bob.0);
    assert!(hidden.people[0].name_hidden);
    assert!(hidden.people[0].handle.is_empty());
    sqlx::query("DELETE FROM taste_reports WHERE reporter = $1")
        .bind(alice.0.0)
        .execute(&world.pool)
        .await
        .unwrap();
    let hidden = world.stops.blocked_people(alice.0, 50, None).await.unwrap();
    assert!(hidden.people[0].name_hidden);
    assert!(hidden.people[0].handle.is_empty());
    let chats = ConversationsService::new(
        PgUnitOfWork::new(world.pool.clone()),
        PgConversationRepository,
        UuidV7Generator,
    );
    assert_eq!(
        chats
            .open_direct(
                bob.0,
                alice.0,
                &UserService::new(PgUserRepository::new(world.pool.clone())),
            )
            .await,
        Err(ConversationsError::NotFound)
    );

    assert!(world.stops.remove(alice.0, bob.0, Block).await.unwrap());
    assert!(
        world
            .stops
            .blocked_people(alice.0, 50, None)
            .await
            .unwrap()
            .people
            .is_empty()
    );
    assert!(world.stops.create(alice.0, bob.0, Block).await.unwrap());
    let hidden = world.stops.blocked_people(alice.0, 50, None).await.unwrap();
    assert_eq!(hidden.people.len(), 1);
    assert_eq!(hidden.people[0].user_id, bob.0);
    assert!(hidden.people[0].name_hidden);
    assert!(hidden.people[0].handle.is_empty());

    assert!(world.stops.remove(alice.0, bob.0, Block).await.unwrap());
    sqlx::query("INSERT INTO contact_stops (from_user, to_user, reason) VALUES ($1, $2, 'block')")
        .bind(alice.0.0)
        .bind(bob.0.0)
        .execute(&world.pool)
        .await
        .unwrap();
    let hidden = world.stops.blocked_people(alice.0, 50, None).await.unwrap();
    assert_eq!(hidden.people.len(), 1);
    assert!(hidden.people[0].name_hidden);
    assert!(hidden.people[0].handle.is_empty());

    // A direct conversation appearing later changes the visibility of the existing block.
    let mut tx = world.pool.begin().await.unwrap();
    let key = relay_server::modules::conversations::DirectKey::new(alice.0, bob.0).unwrap();
    let mut ordered = [alice.0, bob.0];
    ordered.sort_unstable_by_key(|user| user.0);
    PgConversationRepository
        .create_direct(
            &mut tx,
            ConversationId(Uuid::now_v7()),
            &key,
            ordered[0],
            ordered[1],
        )
        .await
        .unwrap();
    tx.commit().await.unwrap();
    let visible = world.stops.blocked_people(alice.0, 50, None).await.unwrap();
    assert!(!visible.people[0].name_hidden);
    let handle: String = sqlx::query_scalar("SELECT handle FROM users WHERE id = $1")
        .bind(bob.0.0)
        .fetch_one(&world.pool)
        .await
        .unwrap();
    assert_eq!(visible.people[0].handle, handle);

    // 2. Closed introduction with an existing chat: freezes true positions and wakes only reporter.
    let chat = world.chat(carol, dave).await;
    let (closed_intro, _, _) = world.introduction(carol, dave, true).await;
    let carol_wakes = world.wake_count(carol).await;
    let dave_wakes = world.wake_count(dave).await;
    world
        .reports
        .report(carol.0, closed_intro, ReportReason::Threat)
        .await
        .unwrap();
    let visible = world.stops.blocked_people(carol.0, 50, None).await.unwrap();
    assert_eq!(visible.people.len(), 1);
    assert_eq!(visible.people[0].user_id, dave.0);
    assert!(!visible.people[0].name_hidden);
    let handle: String = sqlx::query_scalar("SELECT handle FROM users WHERE id = $1")
        .bind(dave.0.0)
        .fetch_one(&world.pool)
        .await
        .unwrap();
    assert_eq!(visible.people[0].handle, handle);
    let frozen: (Option<i64>, Option<i64>) = sqlx::query_as(
        "SELECT frozen_delivered_sequence, frozen_read_sequence FROM contact_stops
         WHERE from_user = $1 AND to_user = $2 AND reason = 'block'",
    )
    .bind(carol.0.0)
    .bind(dave.0.0)
    .fetch_one(&world.pool)
    .await
    .unwrap();
    assert_eq!(frozen, (Some(3), Some(2)));
    assert_eq!(
        world.contact_changed_events(carol).await,
        vec![Some(chat.0)]
    );
    assert!(world.contact_changed_events(dave).await.is_empty());
    assert_eq!(world.wake_count(carol).await, carol_wakes + 1);
    assert_eq!(world.wake_count(dave).await, dave_wakes);
    assert_eq!(
        world.send(dave, chat, 1).await,
        Err(MessagingError::NotFound)
    );

    // 3. Matched introduction: creates stop and contact.changed for reporter.
    let (matched_intro, _, _) = world.introduction(eve, frank, false).await;
    let match_chat = chats
        .open_direct(
            eve.0,
            frank.0,
            &UserService::new(PgUserRepository::new(world.pool.clone())),
        )
        .await
        .unwrap()
        .0;
    sqlx::query(
        "INSERT INTO taste_matches (user_a, user_b, conversation_id, created_at) VALUES ($1, $2, $3, now())",
    )
    .bind(eve.0.0)
    .bind(frank.0.0)
    .bind(match_chat.id.0)
    .execute(&world.pool)
    .await
    .unwrap();
    world
        .reports
        .report(eve.0, matched_intro, ReportReason::Sexual)
        .await
        .unwrap();
    assert_eq!(world.stop_count(eve, frank).await, 1);
    assert_eq!(
        world.contact_changed_events(eve).await,
        vec![Some(match_chat.id.0)]
    );
}

#[tokio::test]
async fn repeat_report_changes_nothing_even_after_unblock_and_under_concurrency() {
    let (_c, world) = World::start(true).await;
    let [alice, bob, carol, dave] = world.people().await;
    let (intro, _, _) = world.introduction(alice, bob, false).await;

    world
        .reports
        .report(alice.0, intro, ReportReason::Spam)
        .await
        .unwrap();
    let original: (Uuid, String) = sqlx::query_as(
        "SELECT id, reason FROM taste_reports WHERE introduction_id = $1 AND reporter = $2",
    )
    .bind(intro)
    .bind(alice.0.0)
    .fetch_one(&world.pool)
    .await
    .unwrap();
    assert_eq!(original.1, "spam");

    // Repeating with another reason changes nothing.
    world
        .reports
        .report(alice.0, intro, ReportReason::Harassment)
        .await
        .unwrap();
    let after: (Uuid, String, i64) = sqlx::query_as(
        "SELECT id, reason, (SELECT count(*) FROM taste_reports WHERE introduction_id = $1) FROM taste_reports WHERE introduction_id = $1 AND reporter = $2",
    )
    .bind(intro)
    .bind(alice.0.0)
    .fetch_one(&world.pool)
    .await
    .unwrap();
    assert_eq!(after, (original.0, "spam".to_owned(), 1));

    // Unblocking and then repeating the old report must NOT re-block.
    assert!(world.stops.remove(alice.0, bob.0, Block).await.unwrap());
    world
        .reports
        .report(alice.0, intro, ReportReason::Spam)
        .await
        .unwrap();
    assert_eq!(world.stop_count(alice, bob).await, 0);

    // Concurrent duplicate report calls converge to one report, one stop, one event.
    let chat = world.chat(carol, dave).await;
    let (intro2, _, _) = world.introduction(carol, dave, false).await;
    let pause = world.hold(STOP_WRITTEN).await;
    let first = spawn!(world, w => w.reports.report(carol.0, intro2, ReportReason::Threat));
    world.until(PAUSED, STOP_WRITTEN).await;
    let second = spawn!(world, w => w.reports.report(carol.0, intro2, ReportReason::Other));
    world.until(PAIR_LOCK, false).await;
    pause.commit().await.unwrap();
    done(first).await.unwrap();
    done(second).await.unwrap();
    assert_eq!(world.stop_count(carol, dave).await, 1);
    assert_eq!(
        world.contact_changed_events(carol).await,
        vec![Some(chat.0)]
    );
    let count: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM taste_reports WHERE introduction_id = $1 AND reporter = $2",
    )
    .bind(intro2)
    .bind(carol.0.0)
    .fetch_one(&world.pool)
    .await
    .unwrap();
    assert_eq!(count, 1);
}

#[tokio::test]
async fn both_people_report_each_other_at_the_same_time() {
    let (_c, world) = World::start(true).await;
    let [alice, bob] = world.people().await;
    let chat = world.chat(alice, bob).await;
    let (intro, _, _) = world.introduction(alice, bob, false).await;

    let mut barrier = world.pool.begin().await.unwrap();
    PgConversationRepository
        .lock_exclusive(&mut barrier)
        .await
        .unwrap();
    let a_task = spawn!(world, w => w.reports.report(alice.0, intro, ReportReason::Harassment));
    let b_task = spawn!(world, w => w.reports.report(bob.0, intro, ReportReason::Threat));
    world.until(BARRIER_WAIT, "ShareLock").await;
    barrier.commit().await.unwrap();

    done(a_task).await.unwrap();
    done(b_task).await.unwrap();
    assert_eq!(world.stop_count(alice, bob).await, 1);
    assert_eq!(world.stop_count(bob, alice).await, 1);
    assert_eq!(
        world.contact_changed_events(alice).await,
        vec![Some(chat.0)]
    );
    assert_eq!(world.contact_changed_events(bob).await, vec![Some(chat.0)]);
    let count: i64 =
        sqlx::query_scalar("SELECT count(*) FROM taste_reports WHERE introduction_id = $1")
            .bind(intro)
            .fetch_one(&world.pool)
            .await
            .unwrap();
    assert_eq!(count, 2);
}

#[tokio::test]
async fn foreign_unknown_and_deleted_caller_return_not_found() {
    let (_c, world) = World::start(false).await;
    let [alice, bob, carol] = world.people().await;
    let (intro, _, _) = world.introduction(alice, bob, false).await;

    assert_eq!(
        world
            .reports
            .report(carol.0, intro, ReportReason::Spam)
            .await,
        Err(TasteError::NotFound)
    );
    assert_eq!(
        world
            .reports
            .report(alice.0, Uuid::now_v7(), ReportReason::Spam)
            .await,
        Err(TasteError::NotFound)
    );
    common::delete_user(&world.pool, alice.0).await.unwrap();
    assert_eq!(
        world
            .reports
            .report(alice.0, intro, ReportReason::Spam)
            .await,
        Err(TasteError::NotFound)
    );
    let reports: i64 = sqlx::query_scalar("SELECT count(*) FROM taste_reports")
        .fetch_one(&world.pool)
        .await
        .unwrap();
    let stops: i64 = sqlx::query_scalar("SELECT count(*) FROM contact_stops")
        .fetch_one(&world.pool)
        .await
        .unwrap();
    assert_eq!((reports, stops), (0, 0));
}

#[tokio::test]
async fn report_obeys_barrier_and_pair_locks_without_deadlock() {
    let (_c, world) = World::start(true).await;
    let [alice, bob, carol, dave, eve, frank, grace, heidi] = world.people().await;

    // 1. Existing block vs report in both orders (never duplicates contact.changed).
    let chat_ab = world.chat(alice, bob).await;
    let (intro_ab, _, _) = world.introduction(alice, bob, false).await;
    let pause = world.hold(STOP_WRITTEN).await;
    let blocking = spawn!(world, w => w.stops.create(alice.0, bob.0, Block));
    world.until(PAUSED, STOP_WRITTEN).await;
    let reporting = spawn!(world, w => w.reports.report(alice.0, intro_ab, ReportReason::Spam));
    world.until(PAIR_LOCK, false).await;
    pause.commit().await.unwrap();
    assert!(done(blocking).await.unwrap());
    done(reporting).await.unwrap();
    assert_eq!(
        world.contact_changed_events(alice).await,
        vec![Some(chat_ab.0)]
    );

    let chat_cd = world.chat(carol, dave).await;
    let (intro_cd, _, _) = world.introduction(carol, dave, false).await;
    let pause = world.hold(STOP_WRITTEN).await;
    let reporting = spawn!(world, w => w.reports.report(carol.0, intro_cd, ReportReason::Spam));
    world.until(PAUSED, STOP_WRITTEN).await;
    let blocking = spawn!(world, w => w.stops.create(carol.0, dave.0, Block));
    world.until(PAIR_LOCK, false).await;
    pause.commit().await.unwrap();
    done(reporting).await.unwrap();
    assert!(!done(blocking).await.unwrap());
    assert_eq!(
        world.contact_changed_events(carol).await,
        vec![Some(chat_cd.0)]
    );

    // 2. Report vs round in both orders.
    let (intro_ef, _, _) = world.introduction(eve, frank, false).await;
    let mut round = world.pool.begin().await.unwrap();
    PgConversationRepository
        .lock_exclusive(&mut round)
        .await
        .unwrap();
    let reporting = spawn!(world, w => w.reports.report(eve.0, intro_ef, ReportReason::Other));
    world.until(BARRIER_WAIT, "ShareLock").await;
    round.commit().await.unwrap();
    done(reporting).await.unwrap();

    let (intro_gh, _, _) = world.introduction(grace, heidi, false).await;
    let pause = world.hold(REPORT_WRITTEN).await;
    let reporting = spawn!(world, w => w.reports.report(grace.0, intro_gh, ReportReason::Other));
    world.until(PAUSED, REPORT_WRITTEN).await;
    let round_pool = world.pool.clone();
    let round_task = tokio::spawn(async move {
        let mut tx = round_pool.begin().await.unwrap();
        PgConversationRepository
            .lock_exclusive(&mut tx)
            .await
            .unwrap();
        tx.commit().await.unwrap();
    });
    world.until(BARRIER_WAIT, "ExclusiveLock").await;
    pause.commit().await.unwrap();
    done(reporting).await.unwrap();
    done(round_task).await;

    // 3. Report vs reply in both orders, and all four operations at once.
    let [p1, p2, p3, p4] = world.people().await;
    let (intro_12, _, _) = world.introduction(p1, p2, false).await;
    let pause = world.hold(STOP_WRITTEN).await;
    let reporting = spawn!(world, w => w.reports.report(p1.0, intro_12, ReportReason::Threat));
    world.until(PAUSED, STOP_WRITTEN).await;
    let replying = spawn!(world, w => simulated_reply_match(&w, p2, p1, intro_12, None));
    world.until(PAIR_LOCK, false).await;
    pause.commit().await.unwrap();
    done(reporting).await.unwrap();
    assert!(!done(replying).await);

    let (intro_34, _, _) = world.introduction(p3, p4, false).await;
    let reply_pause: i64 = 783;
    let pause = world.hold(reply_pause).await;
    let replying =
        spawn!(world, w => simulated_reply_match(&w, p4, p3, intro_34, Some(reply_pause)));
    world.until(PAUSED, reply_pause).await;
    let reporting = spawn!(world, w => w.reports.report(p3.0, intro_34, ReportReason::Harassment));
    world.until(PAIR_LOCK, false).await;
    pause.commit().await.unwrap();
    assert!(done(replying).await);
    done(reporting).await.unwrap();
    assert_eq!(world.stop_count(p3, p4).await, 1);
    assert_eq!(world.contact_changed_events(p3).await.len(), 1);

    // 4. All four (report, block, round, reply) racing together after an exclusive barrier.
    let [q1, q2] = world.people().await;
    let (intro_q, _, _) = world.introduction(q1, q2, false).await;
    let mut gate = world.pool.begin().await.unwrap();
    PgConversationRepository
        .lock_exclusive(&mut gate)
        .await
        .unwrap();
    let t_report = spawn!(world, w => w.reports.report(q1.0, intro_q, ReportReason::Spam));
    let t_block = spawn!(world, w => w.stops.create(q2.0, q1.0, Block));
    let t_reply = spawn!(world, w => simulated_reply_match(&w, q2, q1, intro_q, None));
    let round_pool = world.pool.clone();
    let t_round = tokio::spawn(async move {
        let mut tx = round_pool.begin().await.unwrap();
        PgConversationRepository
            .lock_exclusive(&mut tx)
            .await
            .unwrap();
        tx.commit().await.unwrap();
    });
    world.until(BARRIER_WAIT, "ShareLock").await;
    gate.commit().await.unwrap();
    done(t_report).await.unwrap();
    done(t_block).await.unwrap();
    let _ = done(t_reply).await;
    done(t_round).await;
}

#[tokio::test]
async fn report_works_when_other_person_left_memes_or_deleted_account() {
    let (_c, world) = World::start(false).await;
    let [alice, bob, carol, dave, eve, frank, grace, heidi] = world.people().await;

    // 1. Other person deleted their Memes membership (cascade deletes their side, sets NULL).
    let (intro_ab, _, mem_b) = world.introduction(alice, bob, false).await;
    sqlx::query("DELETE FROM taste_memberships WHERE id = $1")
        .bind(mem_b)
        .execute(&world.pool)
        .await
        .unwrap();
    assert_eq!(
        world
            .reports
            .report(bob.0, intro_ab, ReportReason::Spam)
            .await,
        Err(TasteError::NotFound)
    );
    world
        .reports
        .report(alice.0, intro_ab, ReportReason::Underage)
        .await
        .unwrap();
    assert_eq!(world.stop_count(alice, bob).await, 1);

    // 2. Other person already deleted their account: report succeeds without creating a stop.
    let (intro_cd, _, mem_d) = world.introduction(carol, dave, false).await;
    common::delete_user(&world.pool, dave.0).await.unwrap();
    world
        .reports
        .report(carol.0, intro_cd, ReportReason::Threat)
        .await
        .unwrap();
    assert_eq!(world.stop_count(carol, dave).await, 0);
    sqlx::query("DELETE FROM taste_memberships WHERE id = $1")
        .bind(mem_d)
        .execute(&world.pool)
        .await
        .unwrap();
    world
        .reports
        .report(carol.0, intro_cd, ReportReason::Threat)
        .await
        .unwrap();

    // A first report also succeeds after the deleted person's membership and side are gone.
    let (intro_gh, _, mem_h) = world.introduction(grace, heidi, false).await;
    common::delete_user(&world.pool, heidi.0).await.unwrap();
    sqlx::query("DELETE FROM taste_memberships WHERE id = $1")
        .bind(mem_h)
        .execute(&world.pool)
        .await
        .unwrap();
    world
        .reports
        .report(grace.0, intro_gh, ReportReason::Threat)
        .await
        .unwrap();
    assert_eq!(world.stop_count(grace, heidi).await, 0);

    // 3. Concurrent account deletion in flight when report starts: waits for row lock and succeeds.
    let (intro_ef, _, _) = world.introduction(eve, frank, false).await;
    let mut del_tx = world.pool.begin().await.unwrap();
    common::delete_user(&mut *del_tx, frank.0).await.unwrap();
    let reporting = spawn!(world, w => w.reports.report(eve.0, intro_ef, ReportReason::Threat));
    world.until(WAITS_FOR_ROW, "users").await;
    del_tx.commit().await.unwrap();
    done(reporting).await.unwrap();
    assert_eq!(world.stop_count(eve, frank).await, 0);
    let saved: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM taste_reports WHERE introduction_id = $1 AND reporter = $2",
    )
    .bind(intro_ef)
    .bind(eve.0.0)
    .fetch_one(&world.pool)
    .await
    .unwrap();
    assert_eq!(saved, 1);
}

#[tokio::test]
async fn deleting_introduction_afterwards_keeps_the_report() {
    let (_c, world) = World::start(false).await;
    let [alice, bob, carol] = world.people().await;
    let (intro, mem_a, mem_b) = world.introduction(alice, bob, false).await;

    world
        .reports
        .report(alice.0, intro, ReportReason::Sexual)
        .await
        .unwrap();

    // Deleting the introduction and both memberships leaves the report intact.
    sqlx::query("DELETE FROM taste_introductions WHERE id = $1")
        .bind(intro)
        .execute(&world.pool)
        .await
        .unwrap();
    sqlx::query("DELETE FROM taste_memberships WHERE id IN ($1, $2)")
        .bind(mem_a)
        .bind(mem_b)
        .execute(&world.pool)
        .await
        .unwrap();

    let kept: (Uuid, Uuid, String) = sqlx::query_as(
        "SELECT reporter, reported, reason FROM taste_reports WHERE introduction_id = $1",
    )
    .bind(intro)
    .fetch_one(&world.pool)
    .await
    .unwrap();
    assert_eq!(kept, (alice.0.0, bob.0.0, "sexual".to_owned()));

    // Alice can still repeat idempotently; Bob (who did not report) and Carol get NotFound.
    world
        .reports
        .report(alice.0, intro, ReportReason::Spam)
        .await
        .unwrap();
    assert_eq!(
        world.reports.report(bob.0, intro, ReportReason::Spam).await,
        Err(TasteError::NotFound)
    );
    assert_eq!(
        world
            .reports
            .report(carol.0, intro, ReportReason::Spam)
            .await,
        Err(TasteError::NotFound)
    );
}

#[tokio::test]
async fn stops_switched_off_writes_report_without_stop_and_blocks_reintroduction() {
    let (_c, world) = World::start(false).await;
    let [alice, bob] = world.people().await;
    let chat = world.chat(alice, bob).await;
    let (intro, mem_a, mem_b) = world.introduction(alice, bob, false).await;

    world
        .reports_off
        .report(alice.0, intro, ReportReason::Other)
        .await
        .unwrap();

    assert_eq!(world.stop_count(alice, bob).await, 0);
    assert!(world.contact_changed_events(alice).await.is_empty());
    let report_exists: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM taste_reports WHERE introduction_id = $1 AND reporter = $2 AND reported = $3)",
    )
    .bind(intro)
    .bind(alice.0.0)
    .bind(bob.0.0)
    .fetch_one(&world.pool)
    .await
    .unwrap();
    assert!(report_exists);

    // Chat still works when stops are off, while a duplicate open introduction is forbidden by
    // taste_introductions_pair and taste_reports records the reported pair for round exclusion.
    world.send(bob, chat, 1).await.unwrap();
    let (ua, ub) = if alice.0.0 < bob.0.0 {
        (alice.0.0, bob.0.0)
    } else {
        (bob.0.0, alice.0.0)
    };
    let round2 = 999_i64;
    sqlx::query(
        "INSERT INTO taste_rounds (number, seed, engine_version, trial, state, fence, created_at, completed_at, closes_at)
         VALUES ($1, 1, 'v1', false, 'completed', 0, now(), now(), now() + interval '144 hours')",
    )
    .bind(round2)
    .execute(&world.pool)
    .await
    .unwrap();
    let dup = sqlx::query(
        "INSERT INTO taste_introductions (id, round_number, user_a, user_b, membership_a, membership_b, created_at, closes_at)
         VALUES ($1, $2, $3, $4, $5, $6, now(), now() + interval '144 hours')",
    )
    .bind(Uuid::now_v7())
    .bind(round2)
    .bind(ua)
    .bind(ub)
    .bind(mem_a)
    .bind(mem_b)
    .execute(&world.pool)
    .await
    .unwrap_err();
    assert_eq!(
        dup.as_database_error().unwrap().constraint(),
        Some("taste_introductions_pair")
    );
}

#[tokio::test]
async fn hourly_pruner_removes_only_expired_handled_reports() {
    let (_c, world) = World::start(false).await;
    let [alice, bob] = world.people().await;
    let old = Uuid::now_v7();
    let recent = Uuid::now_v7();
    let unhandled = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO taste_reports (id, reporter, reported, introduction_id, reason, created_at, handled_at)
         VALUES ($1, $4, $5, gen_random_uuid(), 'spam', now() - interval '120 days', now() - interval '91 days'),
                ($2, $4, $5, gen_random_uuid(), 'spam', now() - interval '120 days', now() - interval '89 days'),
                ($3, $4, $5, gen_random_uuid(), 'spam', now() - interval '120 days', NULL)",
    )
    .bind(old)
    .bind(recent)
    .bind(unhandled)
    .bind(alice.0.0)
    .bind(bob.0.0)
    .execute(&world.pool)
    .await
    .unwrap();

    let pruner = TastePruner::new(
        TasteRemoval::new(
            PgUnitOfWork::new(world.pool.clone()),
            PgTasteRepository,
            PgConversationRepository,
            PgUserRepository::new(world.pool.clone()),
            relay_domain::SystemClock,
        ),
        ReportAdmin::new(PgUnitOfWork::new(world.pool.clone()), PgTasteRepository),
    );
    pruner.run_once().await;
    let remaining: Vec<Uuid> = sqlx::query_scalar("SELECT id FROM taste_reports ORDER BY id")
        .fetch_all(&world.pool)
        .await
        .unwrap();
    let mut expected = vec![recent, unhandled];
    expected.sort();
    assert_eq!(remaining, expected);
}

#[tokio::test]
async fn handled_and_old_reports_cli_lists_marks_and_prunes_by_handled_at() {
    assert_eq!(KEPT_DAYS, 90);
    let (_c, world) = World::start(false).await;
    let [alice, bob, carol, dave] = world.people().await;

    let r_old_unhandled = Uuid::now_v7();
    let r1 = Uuid::now_v7();
    let r2 = Uuid::now_v7();
    let r_recent_handled = Uuid::now_v7();
    let r_borderline_handled = Uuid::now_v7();
    let r_expired_handled = Uuid::now_v7();

    for (id, reporter, reported, reason, created_offset, handled_offset) in [
        (
            r_old_unhandled,
            alice.0.0,
            bob.0.0,
            "spam",
            "120 days",
            None,
        ),
        (r1, alice.0.0, carol.0.0, "harassment", "2 days", None),
        (r2, bob.0.0, dave.0.0, "threat", "1 day", None),
        (
            r_recent_handled,
            carol.0.0,
            alice.0.0,
            "sexual",
            "20 days",
            Some("10 days"),
        ),
        (
            r_borderline_handled,
            dave.0.0,
            alice.0.0,
            "underage",
            "120 days",
            Some("89 days"),
        ),
        (
            r_expired_handled,
            dave.0.0,
            bob.0.0,
            "other",
            "120 days",
            Some("91 days"),
        ),
    ] {
        let handled_sql = match handled_offset {
            Some(off) => format!("now() - interval '{off}'"),
            None => "NULL".to_owned(),
        };
        sqlx::raw_sql(AssertSqlSafe(format!(
            "INSERT INTO taste_reports (id, reporter, reported, introduction_id, reason, created_at, handled_at)
             VALUES ('{id}', '{reporter}', '{reported}', '{intro}', '{reason}', now() - interval '{created_offset}', {handled_sql});",
            intro = Uuid::now_v7(),
        )))
        .execute(&world.pool)
        .await
        .unwrap();
    }

    let list_out = command(&world.url, &[]).await;
    assert!(
        list_out.status.success(),
        "{}",
        String::from_utf8_lossy(&list_out.stderr)
    );
    assert!(list_out.stderr.is_empty());
    let stdout = String::from_utf8(list_out.stdout).unwrap();
    let lines: Vec<&str> = stdout.lines().collect();
    assert_eq!(lines.len(), 3);

    let fields0: Vec<&str> = lines[0].split('\t').collect();
    assert_eq!(fields0[0], r2.to_string());
    assert!(
        time::OffsetDateTime::parse(fields0[1], &time::format_description::well_known::Rfc3339)
            .is_ok()
    );
    assert_eq!(fields0[2], "threat");
    assert_eq!(fields0[3], bob.0.0.to_string());
    assert_eq!(fields0[4], dave.0.0.to_string());
    assert_eq!(&fields0[5..], &["introduction", ""]);
    assert!(lines[1].starts_with(&r_old_unhandled.to_string()));
    assert!(lines[2].starts_with(&r1.to_string()));

    // Old handled report (> 90 days after handled_at) is pruned; unhandled old and <90d handled remain.
    let remaining: Vec<Uuid> =
        sqlx::query_scalar("SELECT id FROM taste_reports ORDER BY created_at, id")
            .fetch_all(&world.pool)
            .await
            .unwrap();
    assert_eq!(
        remaining,
        vec![
            r_old_unhandled,
            r_borderline_handled,
            r_recent_handled,
            r1,
            r2
        ]
    );

    // Mark r1 as handled via CLI.
    let handle_out = command(&world.url, &["--handled", &r1.to_string()]).await;
    assert!(
        handle_out.status.success(),
        "{}",
        String::from_utf8_lossy(&handle_out.stderr)
    );
    assert!(handle_out.stdout.is_empty());
    let handled_at: Option<time::OffsetDateTime> =
        sqlx::query_scalar("SELECT handled_at FROM taste_reports WHERE id = $1")
            .bind(r1)
            .fetch_one(&world.pool)
            .await
            .unwrap();
    assert!(handled_at.is_some());

    // Listing again omits r1.
    let list_after = command(&world.url, &[]).await;
    assert!(list_after.status.success());
    let after_stdout = String::from_utf8(list_after.stdout).unwrap();
    let after_lines: Vec<&str> = after_stdout.lines().collect();
    assert_eq!(after_lines.len(), 2);
    assert!(after_lines[0].starts_with(&r2.to_string()));
    assert!(after_lines[1].starts_with(&r_old_unhandled.to_string()));

    sqlx::query(
        "INSERT INTO taste_reports (id, reporter, reported, introduction_id, reason, created_at)
         SELECT gen_random_uuid(), $1, $2, gen_random_uuid(), 'spam', now()
         FROM generate_series(1, 500)",
    )
    .bind(alice.0.0)
    .bind(bob.0.0)
    .execute(&world.pool)
    .await
    .unwrap();
    let limited = command(&world.url, &[]).await;
    assert!(limited.status.success());
    let limited_stdout = String::from_utf8(limited.stdout).unwrap();
    let limited_lines: Vec<_> = limited_stdout.lines().collect();
    assert_eq!(limited_lines.len(), 500);
    assert!(limited_lines[0].starts_with(&r2.to_string()));
    assert!(limited_lines[1].starts_with(&r_old_unhandled.to_string()));
    let warning = String::from_utf8(limited.stderr).unwrap();
    assert!(warning.contains("More than 500"));
    assert!(!warning.contains(&alice.0.0.to_string()));
    assert!(!warning.contains(&r_old_unhandled.to_string()));

    // Invalid or unknown report IDs fail without echoing the ID in stderr.
    let unknown_id = Uuid::now_v7().to_string();
    for bad in [&unknown_id, "not-a-uuid"] {
        let out = command(&world.url, &["--handled", bad]).await;
        assert!(!out.status.success());
        assert!(out.stdout.is_empty());
        assert!(!String::from_utf8_lossy(&out.stderr).contains(bad));
    }
}

#[tokio::test]
async fn reports_command_hides_why_the_database_is_not_reachable() {
    let out = command("postgres:///x?host=/no-such-folder", &[]).await;
    assert!(!out.status.success());
    let stderr = String::from_utf8(out.stderr).unwrap();
    assert!(stderr.contains("database is not reachable"), "{stderr}");
    assert!(!stderr.contains("os error"), "{stderr}");
}

#[tokio::test]
async fn reported_pair_is_excluded_at_reserve_and_save_with_stops_off() {
    let (_container, world) = World::start(false).await;
    let [alice, bob] = world.people().await;
    let (_, rounds) = world.owners(alice, bob).await;
    for (number, reporter) in [(1, alice), (2, bob)] {
        let (reservation, round) = computed(&rounds, number).await;
        assert_eq!(round.pairs.len(), 1);
        // The old introduction and its round are removed after reporting, so that only the report
        // can exclude the pair.
        world
            .next_round
            .store(100, std::sync::atomic::Ordering::Relaxed);
        let (intro, _, _) = world.introduction(alice, bob, true).await;
        world
            .reports_off
            .report(reporter.0, intro, ReportReason::Other)
            .await
            .unwrap();
        assert_eq!(world.stop_count(alice, bob).await, 0);
        assert_eq!(world.stop_count(bob, alice).await, 0);
        sqlx::raw_sql(
            "DELETE FROM taste_introductions; DELETE FROM taste_rounds WHERE number = 100",
        )
        .execute(&world.pool)
        .await
        .unwrap();
        assert_eq!(rounds.save(reservation, round).await.unwrap().pairs, 0);
        assert_eq!(world.introductions_of_round(number).await, 0);
        let waits: Vec<i64> = sqlx::query_scalar("SELECT rounds FROM taste_waits")
            .fetch_all(&world.pool)
            .await
            .unwrap();
        assert_eq!(waits, [number, number]);
        let (next, round) = computed(&rounds, number + 1).await;
        assert!(round.pairs.is_empty());
        rounds
            .discard(next.number, next.owner, next.fence)
            .await
            .unwrap();
        sqlx::query("DELETE FROM taste_reports")
            .execute(&world.pool)
            .await
            .unwrap();
    }
}

#[tokio::test]
async fn a_message_is_sent_while_the_save_of_a_pair_holds_the_barrier() {
    let (_container, world) = World::start(false).await;
    let [alice, bob, carol] = world.people().await;
    let chat = world.chat(alice, carol).await;
    let (_, rounds) = world.owners(alice, bob).await;
    let (reservation, round) = computed(&rounds, 1).await;
    // The save writes the waits after the introduction, so it stops here with both written.
    sqlx::query("INSERT INTO taste_waits SELECT id, 0 FROM taste_memberships")
        .execute(&world.pool)
        .await
        .unwrap();
    let mut blocker = world.pool.begin().await.unwrap();
    sqlx::query("SELECT rounds FROM taste_waits FOR UPDATE")
        .execute(&mut *blocker)
        .await
        .unwrap();
    let saving = tokio::spawn(async move { rounds.save(reservation, round).await });
    world.until(WAITS_FOR_ROW, "taste_waits").await;
    world.until(BARRIER_HELD, "ExclusiveLock").await;
    bounded(world.send(alice, chat, 1)).await.unwrap();
    assert!(!saving.is_finished());
    blocker.commit().await.unwrap();
    assert_eq!(done(saving).await.unwrap().pairs, 1);
    assert_eq!(world.introductions_of_round(1).await, 1);
}

/// Both people are interested while one reports the other and a round is saved. The first of the
/// three is stopped before its commit until the other two wait behind it.
#[tokio::test]
async fn report_mutual_interest_and_round_finish_without_deadlock_in_every_order() {
    use relay_protocol::taste::Reply::Interested;
    enum Order {
        MatchReportRound,
        ReportMatchRound,
        ReportRoundMatch,
    }
    let (_container, world) = World::start(true).await;
    for (number, order) in [
        (1, Order::MatchReportRound),
        (101, Order::ReportMatchRound),
        (201, Order::ReportRoundMatch),
    ] {
        let [alice, bob] = world.people().await;
        let (access, rounds) = world.owners(alice, bob).await;
        let (reservation, round) = computed(&rounds, number).await;
        assert_eq!(round.pairs.len(), 1);
        world
            .next_round
            .store(number + 99, std::sync::atomic::Ordering::Relaxed);
        let (intro, _, _) = world.introduction(alice, bob, false).await;
        let uow = PgUnitOfWork::new(world.pool.clone());
        let replies = IntroductionService::new(
            uow.clone(),
            PgIntroductionRepository,
            PgConversationRepository,
            UserService::new(PgUserRepository::new(world.pool.clone())),
            ConversationsService::new(uow.clone(), PgConversationRepository, UuidV7Generator),
            SyncService::new(uow, PgSyncRepository),
            PgOutboxWriter,
            access,
        );
        let first = replies.reply(alice.0, intro, Interested).await.unwrap();
        assert!(!first.matched);
        let reply = async move { replies.reply(bob.0, intro, Interested).await };
        let reports = Arc::clone(&world.reports);
        let report = async move { reports.report(alice.0, intro, ReportReason::Other).await };
        let save = async move { rounds.save(reservation, round).await };
        let match_first = matches!(order, Order::MatchReportRound);
        let paused_at = if match_first {
            MATCH_WRITTEN
        } else {
            REPORT_WRITTEN
        };
        let gate = world.hold(paused_at).await;
        let (replying, reporting, saving) = match order {
            Order::MatchReportRound => {
                let replying = tokio::spawn(reply);
                world.until(PAUSED, paused_at).await;
                let reporting = tokio::spawn(report);
                world.until(PAIR_LOCK, false).await;
                (replying, reporting, tokio::spawn(save))
            }
            Order::ReportMatchRound => {
                let reporting = tokio::spawn(report);
                world.until(PAUSED, paused_at).await;
                let replying = tokio::spawn(reply);
                world.until(PAIR_LOCK, false).await;
                (replying, reporting, tokio::spawn(save))
            }
            Order::ReportRoundMatch => {
                let reporting = tokio::spawn(report);
                world.until(PAUSED, paused_at).await;
                let saving = tokio::spawn(save);
                world.until(BARRIER_WAIT, "ExclusiveLock").await;
                let replying = tokio::spawn(reply);
                world.until(BARRIER_WAIT, "ShareLock").await;
                (replying, reporting, saving)
            }
        };
        world.until(BARRIER_WAIT, "ExclusiveLock").await;
        gate.commit().await.unwrap();
        let reply = done(replying).await.unwrap();
        done(reporting).await.unwrap();
        assert_eq!(done(saving).await.unwrap().pairs, 0);

        // Either a chat and then a block, or no chat; never a new introduction.
        assert_eq!(reply.matched, match_first);
        let chats: Vec<Uuid> = sqlx::query_scalar(
            "SELECT conversation_id FROM conversation_members WHERE user_id = $1",
        )
        .bind(alice.0.0)
        .fetch_all(&world.pool)
        .await
        .unwrap();
        let chat = reply.conversation.map(|chat| chat.0);
        assert_eq!(chats, Vec::from_iter(chat));
        assert_eq!(world.stop_count(alice, bob).await, 1);
        assert_eq!(
            world.contact_changed_events(alice).await,
            Vec::from_iter(chat.map(Some))
        );
        assert_eq!(world.introductions_of_round(number).await, 0);
    }
}

#[tokio::test]
async fn chat_reports_join_priority_list_handle_and_prune() {
    let (_container, world) = World::start(false).await;
    let [alice, bob] = world.people().await;
    let chat = world.chat(alice, bob).await;
    let urgent = Uuid::now_v7();
    let old = Uuid::now_v7();
    let recent = Uuid::now_v7();
    sqlx::query("INSERT INTO chat_reports (id,reporter,reported,conversation_id,reason,handled_at) VALUES ($1,$4,$5,$6,'threat',NULL), ($2,$4,$5,$6,'spam',now()-interval '91 days'), ($3,$4,$5,$6,'spam',now()-interval '89 days')")
        .bind(urgent).bind(old).bind(recent).bind(alice.0.0).bind(bob.0.0).bind(chat.0)
        .execute(&world.pool).await.unwrap();
    sqlx::query("INSERT INTO taste_reports (id,reporter,reported,introduction_id,reason,created_at) SELECT gen_random_uuid(),$1,$2,gen_random_uuid(),'spam',now()-interval '1 day' FROM generate_series(1,501)")
        .bind(alice.0.0).bind(bob.0.0).execute(&world.pool).await.unwrap();
    let output = command(&world.url, &[]).await;
    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout).unwrap();
    let lines: Vec<_> = stdout.lines().collect();
    assert_eq!(lines.len(), 500);
    let fields: Vec<_> = lines[0].split('\t').collect();
    assert_eq!(fields[0], urgent.to_string());
    assert_eq!(fields[2], "threat");
    assert_eq!(fields[5], "chat");
    assert_eq!(fields[6], chat.0.to_string());
    assert!(
        String::from_utf8(output.stderr)
            .unwrap()
            .contains("More than 500")
    );
    let remaining: Vec<Uuid> = sqlx::query_scalar("SELECT id FROM chat_reports ORDER BY id")
        .fetch_all(&world.pool)
        .await
        .unwrap();
    assert!(!remaining.contains(&old));
    assert!(remaining.contains(&recent));
    assert!(remaining.contains(&urgent));
    let handled = command(&world.url, &["--handled", &urgent.to_string()]).await;
    assert!(handled.status.success());
    let handled_at: Option<time::OffsetDateTime> =
        sqlx::query_scalar("SELECT handled_at FROM chat_reports WHERE id=$1")
            .bind(urgent)
            .fetch_one(&world.pool)
            .await
            .unwrap();
    assert!(handled_at.is_some());
    let handled_again = command(&world.url, &["--handled", &urgent.to_string()]).await;
    assert!(handled_again.status.success());
    let handled_at_again: Option<time::OffsetDateTime> =
        sqlx::query_scalar("SELECT handled_at FROM chat_reports WHERE id=$1")
            .bind(urgent)
            .fetch_one(&world.pool)
            .await
            .unwrap();
    assert_eq!(handled_at, handled_at_again);
}

#[tokio::test]
async fn urgent_reports_survive_both_source_limits() {
    let (_container, world) = World::start(false).await;
    let [alice, bob] = world.people().await;
    let chat = world.chat(alice, bob).await;
    let introduction_report = Uuid::now_v7();
    let chat_report = Uuid::now_v7();
    sqlx::query("INSERT INTO taste_reports (id,reporter,reported,introduction_id,reason,created_at) SELECT gen_random_uuid(),$1,$2,gen_random_uuid(),'spam',now()-interval '1 day' FROM generate_series(1,501)")
        .bind(alice.0.0).bind(bob.0.0).execute(&world.pool).await.unwrap();
    sqlx::query("INSERT INTO taste_reports (id,reporter,reported,introduction_id,reason) VALUES ($1,$2,$3,gen_random_uuid(),'underage')")
        .bind(introduction_report).bind(alice.0.0).bind(bob.0.0).execute(&world.pool).await.unwrap();
    sqlx::query("WITH chats AS (INSERT INTO conversations (id,kind,direct_key) SELECT gen_random_uuid(),'direct',gen_random_uuid()::text FROM generate_series(1,501) RETURNING id) INSERT INTO chat_reports (id,reporter,reported,conversation_id,reason,created_at) SELECT gen_random_uuid(),$1,$2,id,'spam',now()-interval '1 day' FROM chats")
        .bind(alice.0.0).bind(bob.0.0).execute(&world.pool).await.unwrap();
    sqlx::query("INSERT INTO chat_reports (id,reporter,reported,conversation_id,reason) VALUES ($1,$2,$3,$4,'threat')")
        .bind(chat_report).bind(alice.0.0).bind(bob.0.0).bind(chat.0).execute(&world.pool).await.unwrap();
    let output = command(&world.url, &[]).await;
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8(output.stdout).unwrap();
    let lines: Vec<_> = stdout.lines().collect();
    assert_eq!(lines.len(), 500);
    let first: Vec<_> = lines[..2]
        .iter()
        .map(|line| line.split('\t').next().unwrap())
        .collect();
    assert!(first.contains(&introduction_report.to_string().as_str()));
    assert!(first.contains(&chat_report.to_string().as_str()));
}

#[tokio::test]
async fn chat_report_cleanup_drains_batches_without_removing_recent_or_unhandled() {
    let (_container, world) = World::start(false).await;
    let [alice, bob] = world.people().await;
    let chat = world.chat(alice, bob).await;
    sqlx::query("INSERT INTO chat_reports (id,reporter,reported,conversation_id,reason,handled_at) SELECT gen_random_uuid(),$1,$2,$3,'spam',now()-interval '91 days' FROM generate_series(1,501)")
        .bind(alice.0.0).bind(bob.0.0).bind(chat.0).execute(&world.pool).await.unwrap();
    sqlx::query("INSERT INTO chat_reports (id,reporter,reported,conversation_id,reason,handled_at) VALUES (gen_random_uuid(),$1,$2,$3,'spam',now()-interval '89 days'), (gen_random_uuid(),$1,$2,$3,'spam',NULL)")
        .bind(alice.0.0).bind(bob.0.0).bind(chat.0).execute(&world.pool).await.unwrap();
    let admin = relay_server::modules::conversations::ChatReportAdmin::new(
        PgUnitOfWork::new(world.pool.clone()),
        PgConversationRepository,
    );
    assert_eq!(admin.prune_handled(90).await.unwrap(), 501);
    assert_eq!(admin.prune_handled(90).await.unwrap(), 0);
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM chat_reports")
        .fetch_one(&world.pool)
        .await
        .unwrap();
    assert_eq!(count, 2);
}
