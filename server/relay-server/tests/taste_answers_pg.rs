#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
use relay_domain::{DeviceId, UserId, UuidV7Generator};
use relay_server::{
    config::DatabaseConfig,
    infrastructure::postgres::{
        self, PgUnitOfWork, conversations::PgConversationRepository, taste::PgTasteRepository,
        users::PgUserRepository,
    },
    modules::{
        taste::{
            AdultAnswer, Answer, AnswerStatus, JoinOutcome, Profile, TasteAnswersWriter,
            TasteError, TasteService,
        },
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

fn item(card_id: Uuid, answer: &str, tone: Option<&str>, revision: i64) -> Answer {
    Answer {
        card_id,
        answer: answer.into(),
        tone: tone.map(str::to_owned),
        revision,
    }
}

async fn wait_for_lock(pool: &sqlx::PgPool) {
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            let waiting = sqlx::query_scalar!("SELECT EXISTS (SELECT 1 FROM pg_lock_status() WHERE locktype = 'transactionid' AND NOT granted) AS \"waiting!\" /* taste answers */").fetch_one(pool).await.unwrap();
            if waiting { break; }
            tokio::task::yield_now().await;
        }
    }).await.unwrap();
}

#[tokio::test]
async fn cards_answers_and_transaction_races() {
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
    let foreign = UserId(Uuid::now_v7());
    for (id, handle) in [(user, "answeruser"), (foreign, "answerforeign")] {
        sqlx::query!("INSERT INTO users (id, handle, email, password_hash) VALUES ($1, $2, $3, 'hash') /* answers fixture */", id.0, handle, format!("{handle}@example.test")).execute(&pool).await.unwrap();
    }
    let devices = [
        DeviceId(Uuid::now_v7()),
        DeviceId(Uuid::now_v7()),
        DeviceId(Uuid::now_v7()),
    ];
    for (device, owner) in [
        (devices[0], user),
        (devices[1], user),
        (devices[2], foreign),
    ] {
        sqlx::query!("INSERT INTO devices (id, user_id, platform) VALUES ($1, $2, 'ios') /* answers fixture */", device.0, owner.0).execute(&pool).await.unwrap();
    }
    let cards = [
        Uuid::now_v7(),
        Uuid::now_v7(),
        Uuid::now_v7(),
        Uuid::now_v7(),
    ];
    for (index, card) in cards.iter().enumerate() {
        let language = if index == 3 { "fr" } else { "en" };
        let position = index as i32 + 1;
        sqlx::query!("INSERT INTO taste_cards (id, position, language, description, picture_hash, rights_record, withdrawn_at) VALUES ($1, $2, $3, 'description', $4, 'private rights', CASE WHEN $2 = 3 THEN now() ELSE NULL END)", card, position, language, &[1_u8][..]).execute(&pool).await.unwrap();
    }
    let service = Arc::new(TasteService::new(
        PgUnitOfWork::new(pool.clone()),
        PgTasteRepository,
        PgConversationRepository,
        UserService::new(PgUserRepository::new(pool.clone())),
        UuidV7Generator,
    ));
    let profile = Profile {
        nickname: "person".into(),
        city: "city".into(),
        language: "en".into(),
        intent: "open".into(),
        humour_tags: vec![],
    };
    let JoinOutcome::Joined(member) = service
        .join(user, None, AdultAnswer::Confirmed, "1", false, profile)
        .await
        .unwrap()
    else {
        panic!()
    };
    let deck = service.deck(user, member.id, 0, 1).await.unwrap();
    assert_eq!(
        (
            deck.cards.len(),
            deck.cards[0].id,
            deck.cards[0].position,
            deck.next_after
        ),
        (1, cards[0], 1, Some(1))
    );
    let exact = service.deck(user, member.id, 0, 2).await.unwrap();
    assert_eq!(
        (
            exact.cards.len(),
            exact.cards[0].id,
            exact.cards[1].id,
            exact.next_after
        ),
        (2, cards[0], cards[1], None)
    );
    let tail = service
        .deck(user, member.id, deck.cards[0].position, 50)
        .await
        .unwrap();
    assert_eq!(
        (tail.cards.len(), tail.cards[0].id, tail.next_after),
        (1, cards[1], None)
    );
    let empty = service.deck(user, member.id, 2, 50).await.unwrap();
    assert!(empty.cards.is_empty());
    assert_eq!(empty.next_after, None);
    assert!(!format!("{:?}", deck).contains("description"));
    assert_eq!(
        service.deck(user, member.id, 0, 0).await,
        Err(TasteError::InvalidInput)
    );
    assert_eq!(
        service.deck(user, member.id, 0, 51).await,
        Err(TasteError::InvalidInput)
    );
    assert_eq!(
        service.deck(foreign, member.id, 0, 1).await,
        Err(TasteError::NotMember)
    );
    assert!(!format!("{:?}", deck.cards[0]).contains("description"));

    let invalid = [
        item(cards[0], "like", None, 1),
        item(cards[1], "pass", Some("so_me"), 1),
    ];
    assert_eq!(
        service
            .save_answers(user, devices[0], member.id, &invalid)
            .await,
        Err(TasteError::InvalidInput)
    );
    for batch in [
        vec![item(cards[0], "other", None, 1)],
        vec![item(cards[0], "like", Some("bad"), 1)],
        vec![item(cards[0], "like", None, 0)],
        vec![
            item(cards[0], "like", None, 1),
            item(cards[0], "none", None, 2),
        ],
        vec![item(cards[0], "like", None, 1); 51],
    ] {
        assert_eq!(
            service
                .save_answers(user, devices[0], member.id, &batch)
                .await,
            Err(TasteError::InvalidInput)
        );
    }
    assert!(
        service
            .answers(user, member.id, None, 50)
            .await
            .unwrap()
            .answers
            .is_empty()
    );
    assert_eq!(
        service.save_answers(user, devices[2], member.id, &[]).await,
        Err(TasteError::InvalidDevice)
    );
    assert_eq!(
        service
            .save_answers(foreign, devices[2], member.id, &[])
            .await,
        Err(TasteError::NotMember)
    );
    let input = [
        item(cards[2], "skip", None, 1),
        item(cards[0], "like", Some("so_me"), 1),
        item(Uuid::now_v7(), "pass", None, 1),
        item(cards[3], "pass", None, 1),
        item(cards[1], "skip", None, 1),
    ];
    let results = service
        .save_answers(user, devices[0], member.id, &input)
        .await
        .unwrap();
    assert_eq!(
        results.iter().map(|r| r.card_id).collect::<Vec<_>>(),
        input.iter().map(|r| r.card_id).collect::<Vec<_>>()
    );
    assert_eq!(
        results.iter().map(|r| r.status).collect::<Vec<_>>(),
        [
            AnswerStatus::Gone,
            AnswerStatus::Saved,
            AnswerStatus::Gone,
            AnswerStatus::Gone,
            AnswerStatus::Saved
        ]
    );
    assert!(!format!("{:?}", input[1]).contains("so_me"));
    assert_eq!(
        service
            .save_answers(
                user,
                devices[1],
                member.id,
                &[item(cards[0], "like", Some("dark_but_funny"), 1)]
            )
            .await
            .unwrap()[0]
            .status,
        AnswerStatus::Saved
    );
    assert_eq!(
        service
            .answers(user, member.id, None, 50)
            .await
            .unwrap()
            .answers
            .iter()
            .find(|a| a.card_id == cards[0])
            .unwrap()
            .tone
            .as_deref(),
        Some("dark_but_funny")
    );
    assert_eq!(
        service
            .save_answers(
                user,
                devices[0],
                member.id,
                &[item(cards[0], "none", None, 2)]
            )
            .await
            .unwrap()[0]
            .status,
        AnswerStatus::Saved
    );
    assert_eq!(
        service
            .save_answers(
                user,
                devices[0],
                member.id,
                &[item(cards[0], "like", None, 1)]
            )
            .await
            .unwrap()[0]
            .status,
        AnswerStatus::Unchanged
    );
    let page = service.answers(user, member.id, None, 1).await.unwrap();
    assert_eq!(page.answers.len(), 1);
    assert_eq!(page.next_after, Some(page.answers[0].card_id));
    assert!(!format!("{:?}", page).contains("like"));
    let next = service
        .answers(user, member.id, page.next_after, 1)
        .await
        .unwrap();
    assert_eq!(next.answers.len(), 1);
    assert_eq!(next.next_after, None);
    let exact = service.answers(user, member.id, None, 2).await.unwrap();
    assert_eq!(exact.answers.len(), 2);
    assert_eq!(exact.next_after, None);
    assert_eq!(page.answers.len() + next.answers.len(), 2);
    assert!(
        page.answers
            .iter()
            .chain(&next.answers)
            .any(|a| a.card_id == cards[0] && a.answer == "none")
    );
    assert_eq!(
        service.answers(user, member.id, None, 0).await,
        Err(TasteError::InvalidInput)
    );

    // Answering does not take the round's eligibility barrier.
    let uow = PgUnitOfWork::new(pool.clone());
    let mut round = uow.begin().await.unwrap();
    PgConversationRepository
        .lock_exclusive(&mut round)
        .await
        .unwrap();
    assert_eq!(
        tokio::time::timeout(
            Duration::from_secs(5),
            service.save_answers(
                user,
                devices[1],
                member.id,
                &[item(cards[1], "pass", None, 1)]
            )
        )
        .await
        .unwrap()
        .unwrap()[0]
            .status,
        AnswerStatus::Saved
    );
    uow.commit(round).await.unwrap();

    // Hold the same locks as the service after a first request writes, then retry it.
    let mut first = uow.begin().await.unwrap();
    UserService::new(PgUserRepository::new(pool.clone()))
        .lock_active(&mut first, user)
        .await
        .unwrap();
    assert!(
        PgTasteRepository
            .lock_device(&mut first, user, devices[0])
            .await
            .unwrap()
    );
    let pending = item(cards[0], "pass", None, 3);
    assert_eq!(
        PgTasteRepository
            .save(&mut first, member.id, devices[0], "en", &pending)
            .await
            .unwrap(),
        AnswerStatus::Saved
    );
    let worker = service.clone();
    let retry = tokio::spawn(async move {
        worker
            .save_answers(user, devices[0], member.id, &[pending])
            .await
    });
    wait_for_lock(&pool).await;
    uow.commit(first).await.unwrap();
    assert_eq!(
        tokio::time::timeout(Duration::from_secs(5), retry)
            .await
            .unwrap()
            .unwrap()
            .unwrap()[0]
            .status,
        AnswerStatus::Unchanged
    );

    let a = service.clone();
    let b = service.clone();
    let first_batch = [
        item(cards[0], "like", None, 4),
        item(cards[1], "pass", None, 2),
    ];
    let second_batch = [
        item(cards[1], "like", Some("sending_to_friend"), 2),
        item(cards[0], "skip", None, 2),
    ];
    let (one, two) = tokio::time::timeout(Duration::from_secs(5), async {
        tokio::join!(
            a.save_answers(user, devices[0], member.id, &first_batch),
            b.save_answers(user, devices[1], member.id, &second_batch)
        )
    })
    .await
    .unwrap();
    assert!(one.is_ok() && two.is_ok());
    sqlx::query!(
        "UPDATE devices SET revoked_at = now() WHERE id = $1 /* answers revoke */",
        devices[1].0
    )
    .execute(&pool)
    .await
    .unwrap();
    assert_eq!(
        service.save_answers(user, devices[1], member.id, &[]).await,
        Err(TasteError::InvalidDevice)
    );
    // A save that already holds the user lock commits before leave can close the period.
    let mut before_leave = uow.begin().await.unwrap();
    UserService::new(PgUserRepository::new(pool.clone()))
        .lock_active(&mut before_leave, user)
        .await
        .unwrap();
    assert!(
        PgTasteRepository
            .lock_device(&mut before_leave, user, devices[0])
            .await
            .unwrap()
    );
    assert_eq!(
        PgTasteRepository
            .save(
                &mut before_leave,
                member.id,
                devices[0],
                "en",
                &item(cards[0], "pass", None, 5)
            )
            .await
            .unwrap(),
        AnswerStatus::Saved
    );
    let worker = service.clone();
    let leaving = tokio::spawn(async move { worker.leave(user, member.id).await });
    wait_for_lock(&pool).await;
    uow.commit(before_leave).await.unwrap();
    tokio::time::timeout(Duration::from_secs(5), leaving)
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    let saved = sqlx::query_scalar!("SELECT answer FROM taste_answers WHERE membership_id = $1 AND card_id = $2 /* saved before leave */", member.id, cards[0]).fetch_one(&pool).await.unwrap();
    assert_eq!(saved, "pass");
    let profile = Profile {
        nickname: "person".into(),
        city: "city".into(),
        language: "en".into(),
        intent: "open".into(),
        humour_tags: vec![],
    };
    let JoinOutcome::Joined(member) = service
        .join(
            user,
            Some(member.id),
            AdultAnswer::Confirmed,
            "1",
            false,
            profile,
        )
        .await
        .unwrap()
    else {
        panic!()
    };
    let mut gate = pool.begin().await.unwrap();
    sqlx::query!(
        "SELECT id FROM users WHERE id = $1 FOR NO KEY UPDATE /* answer leave race */",
        user.0
    )
    .fetch_one(&mut *gate)
    .await
    .unwrap();
    let worker = service.clone();
    let saving = tokio::spawn(async move {
        worker
            .save_answers(
                user,
                devices[0],
                member.id,
                &[item(cards[0], "none", None, 5)],
            )
            .await
    });
    wait_for_lock(&pool).await;
    sqlx::query!(
        "UPDATE taste_memberships SET left_at = now() WHERE id = $1 /* answer leave race */",
        member.id
    )
    .execute(&mut *gate)
    .await
    .unwrap();
    gate.commit().await.unwrap();
    assert_eq!(
        tokio::time::timeout(Duration::from_secs(5), saving)
            .await
            .unwrap()
            .unwrap(),
        Err(TasteError::NotMember)
    );
    assert_eq!(
        service.answers(user, member.id, None, 50).await,
        Err(TasteError::NotMember)
    );
    assert_eq!(
        service.deck(user, member.id, 0, 1).await,
        Err(TasteError::NotMember)
    );
}
