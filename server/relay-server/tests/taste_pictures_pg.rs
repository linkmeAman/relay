#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};

use relay_domain::{DeviceId, UserId, UuidV7Generator};
use relay_server::{
    commands::matching_cards::{FolderError, MAX_PICTURE_BYTES, read_folder},
    config::DatabaseConfig,
    infrastructure::postgres::{
        self, PgUnitOfWork, conversations::PgConversationRepository, taste::PgTasteRepository,
        users::PgUserRepository,
    },
    modules::{
        taste::{
            AdultAnswer, Answer, CardImportError, CardImportService, JoinOutcome, PictureService,
            Profile, TasteService,
        },
        uow::{EligibilityBarrier, UnitOfWork},
        users::UserService,
    },
};
use sha2::{Digest, Sha256};
use testcontainers_modules::{
    postgres::Postgres,
    testcontainers::{ImageExt, runners::AsyncRunner},
};
use uuid::Uuid;

static COUNTER: AtomicU64 = AtomicU64::new(0);

struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Self {
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "relay-taste-pictures-pg-{}-{n}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn webp_sample(tag: &[u8]) -> Vec<u8> {
    let mut bytes = b"RIFF\x10\x00\x00\x00WEBP".to_vec();
    bytes.extend_from_slice(tag);
    bytes
}

fn jpeg_sample(tag: &[u8]) -> Vec<u8> {
    let mut bytes = vec![0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x10];
    bytes.extend_from_slice(tag);
    bytes
}

fn write_cards_json(dir: &Path, entries: serde_json::Value) {
    fs::write(
        dir.join("cards.json"),
        serde_json::to_vec(&entries).unwrap(),
    )
    .unwrap();
}

fn card_json(
    id: Uuid,
    position: i32,
    language: &str,
    description: &str,
    file: &str,
    rights: &str,
    withdrawn: bool,
) -> serde_json::Value {
    serde_json::json!({
        "id": id,
        "position": position,
        "language": language,
        "description": description,
        "file": file,
        "rights": rights,
        "withdrawn": withdrawn,
    })
}

async fn start_postgres() -> (
    testcontainers_modules::testcontainers::ContainerAsync<Postgres>,
    String,
    sqlx::PgPool,
) {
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
    (container, url, pool)
}

#[tokio::test]
async fn migration_0013_applies_over_0012_and_enforces_constraints() {
    let (_container, _url, pool) = start_postgres().await;
    let previous = sqlx::migrate::Migrator {
        migrations: postgres::MIGRATOR
            .migrations
            .iter()
            .filter(|m| m.version < 13)
            .cloned()
            .collect(),
        ..sqlx::migrate::Migrator::DEFAULT
    };
    previous.run(&pool).await.unwrap();

    // Existing taste_cards row without a taste_pictures row must not block 0013.
    let existing_card = Uuid::now_v7();
    sqlx::query!(
        "INSERT INTO taste_cards (id, position, language, description, picture_hash, rights_record, withdrawn_at)
         VALUES ($1, 1, 'en', 'legacy card', $2, 'CC0', NULL) /* 0013 upgrade */",
        existing_card,
        &[9_u8; 32][..],
    )
    .execute(&pool)
    .await
    .unwrap();

    postgres::MIGRATOR.run(&pool).await.unwrap();
    postgres::MIGRATOR.run(&pool).await.unwrap();

    let hash_32 = [1_u8; 32];
    let webp = webp_sample(b"ok");
    sqlx::query!(
        "INSERT INTO taste_pictures (hash, media_type, bytes) VALUES ($1, 'image/webp', $2) /* 0013 valid */",
        &hash_32[..],
        &webp[..],
    )
    .execute(&pool)
    .await
    .unwrap();

    for (sql, expected_constraint) in [
        (
            "INSERT INTO taste_pictures (hash, media_type, bytes) VALUES ('\\x01', 'image/webp', '\\x01')",
            "taste_pictures_hash_check",
        ),
        (
            "INSERT INTO taste_pictures (hash, media_type, bytes) VALUES (decode(repeat('02', 32), 'hex'), 'image/png', '\\x01')",
            "taste_pictures_media_type_check",
        ),
        (
            "INSERT INTO taste_pictures (hash, media_type, bytes) VALUES (decode(repeat('03', 32), 'hex'), 'image/jpeg', ''::bytea)",
            "taste_pictures_bytes_check",
        ),
        (
            "INSERT INTO taste_pictures (hash, media_type, bytes) VALUES (decode(repeat('04', 32), 'hex'), 'image/jpeg', decode(repeat('aa', 307201), 'hex'))",
            "taste_pictures_bytes_check",
        ),
    ] {
        let err = sqlx::raw_sql(sql).execute(&pool).await.unwrap_err();
        assert_eq!(
            err.as_database_error().unwrap().constraint(),
            Some(expected_constraint),
            "{sql}: {err}"
        );
    }

    pool.close().await;
}

#[tokio::test]
async fn import_pictures_swaps_withdrawals_answered_guards_and_cli() {
    let (_container, db_url, pool) = start_postgres().await;
    postgres::run_migrations(&pool).await.unwrap();

    let pictures = PictureService::new(PgUnitOfWork::new(pool.clone()), PgTasteRepository);
    let importer = Arc::new(CardImportService::new(
        PgUnitOfWork::new(pool.clone()),
        PgTasteRepository,
        PgConversationRepository,
    ));
    let taste = TasteService::new(
        PgUnitOfWork::new(pool.clone()),
        PgTasteRepository,
        PgConversationRepository,
        UserService::new(PgUserRepository::new(pool.clone())),
        UuidV7Generator,
    );

    // Unknown hash returns None.
    assert_eq!(pictures.picture([0xAA; 32]).await.unwrap(), None);

    // Initial deck via the real CLI binary with ONLY RELAY_DATABASE_URL set.
    let dir = TempDir::new();
    let card_a = Uuid::now_v7();
    let card_b = Uuid::now_v7();
    let card_c = Uuid::now_v7();
    let card_shared = Uuid::now_v7();
    let img_a = webp_sample(b"card-a");
    let img_b = jpeg_sample(b"card-b");
    let img_c = webp_sample(b"card-c");
    fs::write(dir.0.join("a.webp"), &img_a).unwrap();
    fs::write(dir.0.join("b.jpg"), &img_b).unwrap();
    fs::write(dir.0.join("c.webp"), &img_c).unwrap();
    let hash_a: [u8; 32] = Sha256::digest(&img_a).into();
    let hash_b: [u8; 32] = Sha256::digest(&img_b).into();
    let hash_c: [u8; 32] = Sha256::digest(&img_c).into();

    write_cards_json(
        &dir.0,
        serde_json::json!([
            card_json(card_a, 1, "en", "desc-a-secret", "a.webp", "owned-a", false),
            card_json(card_b, 2, "en", "desc-b-secret", "b.jpg", "cc0-b", false),
            card_json(
                card_c,
                3,
                "en",
                "desc-c-secret",
                "c.webp",
                "commissioned-c",
                true
            ),
            card_json(
                card_shared,
                4,
                "en",
                "desc-shared",
                "a.webp",
                "owned-a",
                false
            ),
        ]),
    );

    let bin = env!("CARGO_BIN_EXE_relay-server");
    let first_cli = Command::new(bin)
        .args(["matching-cards", dir.0.to_str().unwrap()])
        .env("RELAY_DATABASE_URL", &db_url)
        .env_remove("RELAY_BIND_ADDR")
        .env_remove("RELAY_PUBLIC_BASE_URL")
        .env_remove("RELAY_SMTP_URL")
        .env_remove("RELAY_SMTP_FROM")
        .env_remove("RELAY_TOKEN_KEYS_FILE")
        .output()
        .unwrap();
    assert!(
        first_cli.status.success(),
        "cli failed: {}",
        String::from_utf8_lossy(&first_cli.stderr)
    );
    let first_stdout = String::from_utf8_lossy(&first_cli.stdout);
    assert_eq!(
        first_stdout.trim(),
        "inserted=4 updated=0 withdrawn=1 pictures=3"
    );
    assert!(!first_stdout.contains("desc-") && !first_stdout.contains(&card_a.to_string()));

    let withdrawn_at_1 = sqlx::query_scalar!(
        "SELECT withdrawn_at FROM taste_cards WHERE id = $1 /* initial withdrawn_at */",
        card_c
    )
    .fetch_one(&pool)
    .await
    .unwrap()
    .expect("card_c must be withdrawn");

    // Running import twice changes nothing (including withdrawn_at) and prints zero counts.
    let second_cli = Command::new(bin)
        .args(["matching-cards", dir.0.to_str().unwrap()])
        .env("RELAY_DATABASE_URL", &db_url)
        .env_remove("RELAY_BIND_ADDR")
        .output()
        .unwrap();
    assert!(second_cli.status.success());
    assert_eq!(
        String::from_utf8_lossy(&second_cli.stdout).trim(),
        "inserted=0 updated=0 withdrawn=0 pictures=0"
    );
    let withdrawn_at_2 = sqlx::query_scalar!(
        "SELECT withdrawn_at FROM taste_cards WHERE id = $1 /* second withdrawn_at */",
        card_c
    )
    .fetch_one(&pool)
    .await
    .unwrap()
    .unwrap();
    assert_eq!(withdrawn_at_1, withdrawn_at_2);

    // Replaying the old folder cannot restore a withdrawn card, and rolls back all entries.
    let mut old_cards = read_folder(&dir.0).unwrap();
    let old = old_cards.iter_mut().find(|card| card.id == card_c).unwrap();
    let position = old.position;
    old.withdrawn = false;
    old_cards
        .iter_mut()
        .find(|card| card.id == card_b)
        .unwrap()
        .description = "must roll back".into();
    let refusal = importer.import(&old_cards).await.unwrap_err();
    assert_eq!(refusal, CardImportError::WithdrawnCard { position });
    assert!(
        refusal
            .to_string()
            .contains(&format!("position {position}"))
    );
    assert!(!refusal.to_string().contains("desc-c-secret"));
    assert_eq!(
        sqlx::query_scalar!(
            "SELECT description FROM taste_cards WHERE id = $1 /* refused restore rollback */",
            card_b
        )
        .fetch_one(&pool)
        .await
        .unwrap(),
        "desc-b-secret"
    );
    assert_eq!(
        sqlx::query_scalar!(
            "SELECT withdrawn_at FROM taste_cards WHERE id = $1 /* refused restoration */",
            card_c
        )
        .fetch_one(&pool)
        .await
        .unwrap(),
        Some(withdrawn_at_1)
    );

    // PictureService serves active cards with redacted Debug, and hides withdrawn cards.
    let got_a = pictures.picture(hash_a).await.unwrap().unwrap();
    assert_eq!(got_a.media_type, "image/webp");
    assert_eq!(got_a.bytes, img_a);
    assert_eq!(format!("{got_a:?}"), "Picture([redacted])");

    let got_b = pictures.picture(hash_b).await.unwrap().unwrap();
    assert_eq!(got_b.media_type, "image/jpeg");
    assert_eq!(got_b.bytes, img_b);

    assert_eq!(pictures.picture(hash_c).await.unwrap(), None);

    // Enroll a user so we can check deck visibility and answered-card picture protection.
    let user = UserId(Uuid::now_v7());
    let device = DeviceId(Uuid::now_v7());
    sqlx::query!(
        "INSERT INTO users (id, handle, email, password_hash) VALUES ($1, 'picuser', 'picuser@example.test', 'hash') /* taste pictures fixture */",
        user.0
    )
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query!(
        "INSERT INTO devices (id, user_id, platform) VALUES ($1, $2, 'android') /* taste pictures fixture */",
        device.0,
        user.0
    )
    .execute(&pool)
    .await
    .unwrap();
    let profile = Profile {
        nickname: "Pic".into(),
        city: "City".into(),
        language: "en".into(),
        intent: "open".into(),
        humour_tags: vec![],
    };
    let JoinOutcome::Joined(member) = taste
        .join(user, None, AdultAnswer::Confirmed, "1", false, profile)
        .await
        .unwrap()
    else {
        panic!()
    };

    let deck = taste.deck(user, member.id, 0, 50).await.unwrap();
    assert_eq!(
        deck.cards.iter().map(|c| c.id).collect::<Vec<_>>(),
        vec![card_a, card_b, card_shared]
    );

    // Save an answer on card_a.
    taste
        .save_answers(
            user,
            device,
            member.id,
            &[Answer {
                card_id: card_a,
                answer: "like".into(),
                tone: None,
                revision: 1,
            }],
        )
        .await
        .unwrap();

    // A second real importer waits until the first has committed its new card.
    sqlx::raw_sql("CREATE FUNCTION pause_card_import() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN PERFORM pg_advisory_xact_lock(871234); RETURN NEW; END $$; CREATE TRIGGER pause_card_import BEFORE INSERT ON taste_cards FOR EACH ROW EXECUTE FUNCTION pause_card_import();").execute(&pool).await.unwrap();
    let mut gate = pool.begin().await.unwrap();
    sqlx::query("SELECT pg_advisory_xact_lock(871234)")
        .execute(&mut *gate)
        .await
        .unwrap();
    let mut concurrent_cards = read_folder(&dir.0).unwrap();
    let mut new_card = concurrent_cards
        .iter()
        .find(|card| card.id == card_b)
        .unwrap()
        .clone();
    new_card.id = Uuid::now_v7();
    new_card.position = 6;
    let newly_added = new_card.clone();
    concurrent_cards.push(new_card);
    let first_import = {
        let importer = importer.clone();
        let cards = concurrent_cards.clone();
        tokio::spawn(async move { importer.import(&cards).await })
    };
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            let waiting: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM pg_locks WHERE locktype = 'advisory' AND objid = 871234 AND NOT granted)").fetch_one(&pool).await.unwrap();
            if waiting { break; }
            tokio::task::yield_now().await;
        }
    }).await.unwrap();
    let second_import = {
        let importer = importer.clone();
        tokio::spawn(async move { importer.import(&concurrent_cards).await })
    };
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            let waiting: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM pg_locks WHERE relation = 'taste_cards'::regclass AND mode = 'ShareRowExclusiveLock' AND NOT granted) /* second import */").fetch_one(&pool).await.unwrap();
            if waiting { break; }
            tokio::task::yield_now().await;
        }
    }).await.unwrap();
    gate.commit().await.unwrap();
    assert_eq!(
        tokio::time::timeout(Duration::from_secs(5), first_import)
            .await
            .unwrap()
            .unwrap()
            .unwrap()
            .inserted,
        1
    );
    assert_eq!(
        tokio::time::timeout(Duration::from_secs(5), second_import)
            .await
            .unwrap()
            .unwrap()
            .unwrap()
            .inserted,
        0
    );
    sqlx::raw_sql(
        "DROP TRIGGER pause_card_import ON taste_cards; DROP FUNCTION pause_card_import();",
    )
    .execute(&pool)
    .await
    .unwrap();

    // The table lock serializes imports while an answer can still take its card row lock.
    let mut first = pool.begin().await.unwrap();
    sqlx::query!("LOCK TABLE taste_cards IN SHARE ROW EXCLUSIVE MODE /* first import */")
        .execute(&mut *first)
        .await
        .unwrap();
    let mut next_cards = read_folder(&dir.0).unwrap();
    let mut added = next_cards
        .iter()
        .find(|card| card.id == card_b)
        .unwrap()
        .clone();
    added.id = Uuid::now_v7();
    added.position = 5;
    let added_id = added.id;
    sqlx::query!("INSERT INTO taste_cards (id, position, language, description, picture_hash, rights_record) VALUES ($1, $2, $3, $4, $5, $6) /* first import */", added.id, added.position, added.language, added.description, &added.picture_hash[..], added.rights).execute(&mut *first).await.unwrap();
    next_cards.push(added);
    let pending = {
        let importer = importer.clone();
        tokio::spawn(async move { importer.import(&next_cards).await })
    };
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            let waiting: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM pg_locks WHERE relation = 'taste_cards'::regclass AND mode = 'ShareRowExclusiveLock' AND NOT granted)").fetch_one(&pool).await.unwrap();
            if waiting { break; }
            tokio::task::yield_now().await;
        }
    }).await.unwrap();
    tokio::time::timeout(
        Duration::from_secs(5),
        taste.save_answers(
            user,
            device,
            member.id,
            &[Answer {
                card_id: newly_added.id,
                answer: "like".into(),
                tone: None,
                revision: 1,
            }],
        ),
    )
    .await
    .unwrap()
    .unwrap();
    first.commit().await.unwrap();
    let counts = tokio::time::timeout(Duration::from_secs(5), pending)
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    assert_eq!(counts.inserted, 0);
    assert_eq!(counts.updated, 0);
    let newly_added_id = newly_added.id;
    let mut changed_picture = newly_added;
    changed_picture.picture_hash = [99; 32];
    let entry = changed_picture.entry_number;
    assert_eq!(
        importer.import(&[changed_picture]).await.unwrap_err(),
        CardImportError::PictureLockedByAnswers { entry }
    );

    // Swapped/rotated positions (1->2, 2->3, 3->1) work despite UNIQUE(position),
    // and updating unanswered card_b's picture + answered card_a's description succeeds.
    let img_b2 = jpeg_sample(b"card-b-v2");
    let hash_b2: [u8; 32] = Sha256::digest(&img_b2).into();
    fs::write(dir.0.join("b2.jpg"), &img_b2).unwrap();
    write_cards_json(
        &dir.0,
        serde_json::json!([
            card_json(
                card_a,
                2,
                "en",
                "desc-a-updated",
                "a.webp",
                "owned-a",
                false
            ),
            card_json(card_b, 3, "en", "desc-b-secret", "b2.jpg", "cc0-b", false),
            card_json(
                card_c,
                1,
                "en",
                "desc-c-secret",
                "c.webp",
                "commissioned-c",
                true
            ),
            card_json(
                card_shared,
                4,
                "en",
                "desc-shared",
                "a.webp",
                "owned-a",
                false
            ),
        ]),
    );
    let swap_counts = importer
        .import(&read_folder(&dir.0).unwrap())
        .await
        .unwrap();
    // card_a (pos 1->2 + description), card_b (pos 2->3 + picture), and card_c (pos 3->1) all updated.
    assert_eq!(
        swap_counts,
        relay_server::modules::taste::ImportCounts {
            inserted: 0,
            updated: 3,
            withdrawn: 0,
            pictures: 1,
        }
    );
    let withdrawn_at_after_swap = sqlx::query_scalar!(
        "SELECT withdrawn_at FROM taste_cards WHERE id = $1 /* withdrawn_at after swap */",
        card_c
    )
    .fetch_one(&pool)
    .await
    .unwrap()
    .unwrap();
    assert_eq!(withdrawn_at_1, withdrawn_at_after_swap);
    assert_eq!(
        pictures.picture(hash_b2).await.unwrap().unwrap().bytes,
        img_b2
    );

    // Attempting to change answered card_a's picture refuses the WHOLE folder, leaving card_b untouched too.
    let img_a2 = webp_sample(b"card-a-forbidden");
    fs::write(dir.0.join("a2.webp"), &img_a2).unwrap();
    write_cards_json(
        &dir.0,
        serde_json::json!([
            card_json(
                card_b,
                3,
                "en",
                "should-roll-back",
                "b2.jpg",
                "cc0-b",
                false
            ),
            card_json(
                card_a,
                2,
                "en",
                "desc-a-updated",
                "a2.webp",
                "owned-a",
                false
            ),
            card_json(
                card_c,
                1,
                "en",
                "desc-c-secret",
                "c.webp",
                "commissioned-c",
                true
            ),
            card_json(
                card_shared,
                4,
                "en",
                "desc-shared",
                "a.webp",
                "owned-a",
                false
            ),
        ]),
    );
    let err = importer
        .import(&read_folder(&dir.0).unwrap())
        .await
        .unwrap_err();
    assert_eq!(err, CardImportError::PictureLockedByAnswers { entry: 2 });
    assert!(!err.to_string().contains(&card_a.to_string()));
    assert_eq!(
        pictures.picture(hash_a).await.unwrap().unwrap().bytes,
        img_a
    );
    let card_b_desc = sqlx::query_scalar!(
        "SELECT description FROM taste_cards WHERE id = $1 /* rollback check */",
        card_b
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(card_b_desc, "desc-b-secret");

    // CLI also exits non-zero and refuses without printing contents when answered picture changes.
    let refused_cli = Command::new(bin)
        .args(["matching-cards", dir.0.to_str().unwrap()])
        .env("RELAY_DATABASE_URL", &db_url)
        .output()
        .unwrap();
    assert!(!refused_cli.status.success());
    let stderr = String::from_utf8_lossy(&refused_cli.stderr);
    assert!(stderr.contains("entry 2"));
    assert!(!stderr.contains("should-roll-back") && !stderr.contains(&card_a.to_string()));

    // Refuses taking a position occupied by an untouched existing card.
    let untouched_pos = 99;
    let untouched_id = Uuid::now_v7();
    sqlx::query!(
        "INSERT INTO taste_cards (id, position, language, description, picture_hash, rights_record, withdrawn_at)
         VALUES ($1, $2, 'de', 'untouched', $3, 'CC0', NULL) /* untouched position */",
        untouched_id,
        untouched_pos,
        &hash_c[..],
    )
    .execute(&pool)
    .await
    .unwrap();
    let newcomer = Uuid::now_v7();
    write_cards_json(
        &dir.0,
        serde_json::json!([card_json(
            newcomer,
            untouched_pos,
            "en",
            "newcomer",
            "a.webp",
            "owned-a",
            false,
        )]),
    );
    assert_eq!(
        importer
            .import(&read_folder(&dir.0).unwrap())
            .await
            .unwrap_err(),
        CardImportError::PositionTaken { entry: 1 }
    );

    // Withdrawing one of two cards sharing hash_a keeps the picture; withdrawing both hides both picture and deck entries.
    write_cards_json(
        &dir.0,
        serde_json::json!([
            card_json(card_a, 2, "en", "desc-a-updated", "a.webp", "owned-a", true),
            card_json(
                card_shared,
                4,
                "en",
                "desc-shared",
                "a.webp",
                "owned-a",
                false
            ),
        ]),
    );
    let w1 = importer
        .import(&read_folder(&dir.0).unwrap())
        .await
        .unwrap();
    assert_eq!(w1.withdrawn, 1);
    assert!(pictures.picture(hash_a).await.unwrap().is_some());
    let deck_after_one = taste.deck(user, member.id, 0, 50).await.unwrap();
    assert!(!deck_after_one.cards.iter().any(|c| c.id == card_a));
    assert!(deck_after_one.cards.iter().any(|c| c.id == card_shared));

    write_cards_json(
        &dir.0,
        serde_json::json!([
            card_json(card_a, 2, "en", "desc-a-updated", "a.webp", "owned-a", true),
            card_json(
                card_shared,
                4,
                "en",
                "desc-shared",
                "a.webp",
                "owned-a",
                true
            ),
        ]),
    );
    let w2 = importer
        .import(&read_folder(&dir.0).unwrap())
        .await
        .unwrap();
    assert_eq!(w2.withdrawn, 1);
    assert_eq!(pictures.picture(hash_a).await.unwrap(), None);
    let deck_after_both = taste.deck(user, member.id, 0, 50).await.unwrap();
    assert_eq!(
        deck_after_both
            .cards
            .iter()
            .map(|c| c.id)
            .collect::<Vec<_>>(),
        vec![card_b, added_id, newly_added_id]
    );

    // Import waits for the exclusive eligibility barrier before proceeding.
    let uow = PgUnitOfWork::new(pool.clone());
    let mut round = uow.begin().await.unwrap();
    PgConversationRepository
        .lock_exclusive(&mut round)
        .await
        .unwrap();
    write_cards_json(
        &dir.0,
        serde_json::json!([card_json(
            card_b,
            3,
            "en",
            "desc-b-after-barrier",
            "b2.jpg",
            "cc0-b",
            false,
        )]),
    );
    let cards_for_barrier = read_folder(&dir.0).unwrap();
    let importer_bg = importer.clone();
    let import_task = tokio::spawn(async move { importer_bg.import(&cards_for_barrier).await });
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            let waiting = sqlx::query_scalar!(
                "SELECT EXISTS (SELECT 1 FROM pg_lock_status() WHERE locktype = 'advisory' AND NOT granted) AS \"waiting!\" /* import barrier */"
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
    let barrier_counts = tokio::time::timeout(Duration::from_secs(5), import_task)
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    assert_eq!(barrier_counts.updated, 1);

    // Also verify exact 300 KB boundary succeeds via read_folder + DB import.
    let mut exact = webp_sample(b"");
    exact.resize(MAX_PICTURE_BYTES, 0);
    fs::write(dir.0.join("exact.webp"), &exact).unwrap();
    let exact_id = Uuid::now_v7();
    let exact_hash: [u8; 32] = Sha256::digest(&exact).into();
    write_cards_json(
        &dir.0,
        serde_json::json!([card_json(
            exact_id,
            10,
            "fr",
            "exact 300kb",
            "exact.webp",
            "CC0",
            false,
        )]),
    );
    let exact_counts = importer
        .import(&read_folder(&dir.0).unwrap())
        .await
        .unwrap();
    assert_eq!((exact_counts.inserted, exact_counts.pictures), (1, 1));
    assert_eq!(
        pictures
            .picture(exact_hash)
            .await
            .unwrap()
            .unwrap()
            .bytes
            .len(),
        MAX_PICTURE_BYTES
    );

    pool.close().await;
}

#[test]
fn folder_refusal_sanity_check_never_touches_database() {
    let dir = TempDir::new();
    assert_eq!(
        read_folder(&dir.0).unwrap_err(),
        FolderError::MissingManifest
    );
}
