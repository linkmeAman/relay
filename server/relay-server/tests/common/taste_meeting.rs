//! People, cards, introductions and services for tests of the introduction routes.
#![allow(dead_code)]

use std::sync::Arc;

use relay_domain::{UserId, UuidV7Generator};
use relay_server::{
    config::MatchingAccess,
    infrastructure::postgres::{
        PgUnitOfWork, conversations::PgConversationRepository, outbox::PgOutboxWriter,
        sync::PgSyncRepository, taste::PgTasteRepository,
        taste_introductions::PgIntroductionRepository, users::PgUserRepository,
    },
    modules::{
        conversations::{ContactStopsService, ConversationsService},
        sync::SyncService,
        taste::{IntroductionService, ReportService},
        users::UserService,
    },
};
use sqlx::PgPool;
use uuid::Uuid;

pub type Introductions = IntroductionService<
    PgUnitOfWork,
    PgIntroductionRepository,
    PgConversationRepository,
    PgUserRepository,
    UuidV7Generator,
    PgSyncRepository,
    PgOutboxWriter,
>;

type Stops = ContactStopsService<
    PgUnitOfWork,
    PgConversationRepository,
    PgUserRepository,
    PgSyncRepository,
    PgOutboxWriter,
>;

pub type Reports = ReportService<
    PgUnitOfWork,
    PgTasteRepository,
    PgConversationRepository,
    Arc<Stops>,
    UuidV7Generator,
>;

pub fn introductions(pool: &PgPool, access: MatchingAccess) -> Arc<Introductions> {
    let uow = PgUnitOfWork::new(pool.clone());
    Arc::new(IntroductionService::new(
        uow.clone(),
        PgIntroductionRepository,
        PgConversationRepository,
        UserService::new(PgUserRepository::new(pool.clone())),
        ConversationsService::new(uow.clone(), PgConversationRepository, UuidV7Generator),
        SyncService::new(uow, PgSyncRepository),
        PgOutboxWriter,
        access,
    ))
}

pub fn reports(pool: &PgPool) -> Arc<Reports> {
    let uow = PgUnitOfWork::new(pool.clone());
    let stops = Arc::new(ContactStopsService::new(
        uow.clone(),
        PgConversationRepository,
        UserService::new(PgUserRepository::new(pool.clone())),
        SyncService::new(uow.clone(), PgSyncRepository),
        PgOutboxWriter,
    ));
    Arc::new(ReportService::new(
        uow,
        PgTasteRepository,
        PgConversationRepository,
        stops,
        UuidV7Generator,
        true,
    ))
}

/// One person with an open membership.
#[derive(Clone, Copy)]
pub struct Member {
    pub user: UserId,
    pub id: Uuid,
    pub nickname: &'static str,
}

pub async fn member(pool: &PgPool, user: UserId, nickname: &'static str) -> Member {
    sqlx::query(
        "INSERT INTO taste_adult_answers (user_id, answer, answered_at)
         VALUES ($1, 'confirmed', now())",
    )
    .bind(user.0)
    .execute(pool)
    .await
    .unwrap();
    let id = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO taste_memberships (id, user_id, nickname, city, language, intent, humour_tags,
            consent_version, consented_at, introductions_enabled, paused, generation, joined_at)
         VALUES ($1, $2, $3, 'city', 'en', 'open', '{}', '1', now(), true, false, 0,
            now() - interval '10 days')",
    )
    .bind(id)
    .bind(user.0)
    .bind(nickname)
    .execute(pool)
    .await
    .unwrap();
    Member { user, id, nickname }
}

/// A card whose picture is 32 times `hash`.
pub async fn card(
    pool: &PgPool,
    position: i32,
    hash: u8,
    media_type: &str,
    bytes: &[u8],
    withdrawn: bool,
) -> Uuid {
    sqlx::query("INSERT INTO taste_pictures (hash, media_type, bytes) VALUES ($1, $2, $3)")
        .bind(&[hash; 32][..])
        .bind(media_type)
        .bind(bytes)
        .execute(pool)
        .await
        .unwrap();
    let id = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO taste_cards (id, position, language, description, picture_hash, rights_record,
            withdrawn_at)
         VALUES ($1, $2, 'en', 'card', $3, 'rights', CASE WHEN $4 THEN now() END)",
    )
    .bind(id)
    .bind(position)
    .bind(&[hash; 32][..])
    .bind(withdrawn)
    .execute(pool)
    .await
    .unwrap();
    id
}

/// An open introduction from its own completed round.
pub async fn introduce(pool: &PgPool, round: i64, mut pair: [Member; 2], cards: &[Uuid]) -> Uuid {
    pair.sort_unstable_by_key(|member| member.user.0);
    let [a, b] = pair;
    sqlx::query(
        "INSERT INTO taste_rounds (number, seed, engine_version, trial, state, fence, created_at,
            completed_at, closes_at)
         VALUES ($1, 1, 'test', false, 'completed', 0, now(), now(), now() + interval '144 hours')",
    )
    .bind(round)
    .execute(pool)
    .await
    .unwrap();
    let id = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO taste_introductions (id, round_number, user_a, user_b, membership_a,
            membership_b, created_at, closes_at)
         VALUES ($1, $2, $3, $4, $5, $6, now(), now() + interval '144 hours')",
    )
    .bind(id)
    .bind(round)
    .bind(a.user.0)
    .bind(b.user.0)
    .bind(a.id)
    .bind(b.id)
    .execute(pool)
    .await
    .unwrap();
    for (own, other) in [(a, b), (b, a)] {
        sqlx::query(
            "INSERT INTO taste_introduction_sides (introduction_id, round_number, membership_id,
                user_id, other_user_id, other_nickname)
             VALUES ($1, $2, $3, $4, $5, $6)",
        )
        .bind(id)
        .bind(round)
        .bind(own.id)
        .bind(own.user.0)
        .bind(other.user.0)
        .bind(other.nickname)
        .execute(pool)
        .await
        .unwrap();
    }
    for (position, card) in (1_i16..).zip(cards) {
        sqlx::query(
            "INSERT INTO taste_introduction_likes (introduction_id, position, card_id)
             VALUES ($1, $2, $3)",
        )
        .bind(id)
        .bind(position)
        .bind(card)
        .execute(pool)
        .await
        .unwrap();
    }
    id
}
