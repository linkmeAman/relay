#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Transactional contact-change notification and HTTP block/unblock checks (ADR-063).

#[path = "common/database.rs"]
mod database;

mod common;
#[path = "common/contact_stops.rs"]
mod common_stops;

use common_stops::{Fixture, LogBuffer, block, get, request, request_body, unblock};
use relay_domain::{UserId, UuidV7Generator};
use relay_server::{
    infrastructure::{
        outbox::{OutboxError, OutboxRow, OutboxWriter},
        postgres::{
            PgTx, PgUnitOfWork, conversations::PgConversationRepository, sync::PgSyncRepository,
            users::PgUserRepository,
        },
    },
    modules::{
        conversations::{
            BlockedPeoplePage, BlockedPersonCursor,
            ContactStopReason::{Block, Ended},
            ContactStopsService, ConversationsError, ConversationsService,
        },
        sync::SyncService,
        uow::StorageError,
        users::UserService,
    },
    transport::http,
};
use std::sync::Arc;
use uuid::Uuid;

type ContactEventRow = (Uuid, Option<Uuid>, Option<Uuid>, Option<i64>, Option<Uuid>);

struct FailOutbox;
impl OutboxWriter<PgTx> for FailOutbox {
    async fn insert_rows(&self, _: &mut PgTx, _: &[OutboxRow]) -> Result<(), OutboxError> {
        Err(StorageError.into())
    }
}

struct MissingStops;
impl http::ContactStopsApi for MissingStops {
    async fn change(&self, _: UserId, _: UserId, _: bool) -> Result<bool, ConversationsError> {
        Err(ConversationsError::NotFound)
    }

    async fn blocked_people(
        &self,
        _: UserId,
        _: usize,
        _: Option<BlockedPersonCursor>,
    ) -> Result<BlockedPeoplePage, ConversationsError> {
        Err(ConversationsError::NotFound)
    }
}

#[tokio::test]
async fn owner_event_and_stop_commit_or_roll_back_together() {
    let fx = Fixture::start().await;
    let owner = fx.user("owner_1").await;
    let peer = fx.user("peer_1").await;
    let chatless = fx.user("peer_2").await;
    let uow = PgUnitOfWork::new(fx.pool.clone());
    let conversations =
        ConversationsService::new(uow.clone(), PgConversationRepository, UuidV7Generator);
    let users = UserService::new(PgUserRepository::new(fx.pool.clone()));
    let (chat, _) = conversations
        .open_direct(owner, peer, &users)
        .await
        .unwrap();
    let stops = &fx.stops;
    assert!(stops.create(owner, peer, Block).await.unwrap());
    assert!(!stops.create(owner, peer, Block).await.unwrap());
    assert!(stops.create(owner, chatless, Block).await.unwrap());
    assert!(
        stops
            .create(owner, UserId(Uuid::now_v7()), Block)
            .await
            .is_err()
    );
    let events: Vec<ContactEventRow> = sqlx::query_as(
        "SELECT user_id, conversation_id, message_id, sequence_number, actor_id
         FROM user_events WHERE event_type = 'contact.changed'",
    )
    .fetch_all(&fx.pool)
    .await
    .unwrap();
    assert_eq!(events, vec![(owner.0, Some(chat.id.0), None, None, None)]);
    let wakes: Vec<(Uuid,)> =
        sqlx::query_as("SELECT user_id FROM outbox_events WHERE topic = 'wake'")
            .fetch_all(&fx.pool)
            .await
            .unwrap();
    assert_eq!(wakes, vec![(owner.0,)]);
    assert!(stops.remove(owner, peer, Block).await.unwrap());
    assert!(!stops.remove(owner, peer, Block).await.unwrap());
    let events: Vec<(Uuid,)> =
        sqlx::query_as("SELECT user_id FROM user_events WHERE event_type = 'contact.changed'")
            .fetch_all(&fx.pool)
            .await
            .unwrap();
    let wakes: Vec<(Uuid,)> =
        sqlx::query_as("SELECT user_id FROM outbox_events WHERE topic = 'wake'")
            .fetch_all(&fx.pool)
            .await
            .unwrap();
    assert_eq!(events, vec![(owner.0,), (owner.0,)]);
    assert_eq!(wakes, vec![(owner.0,), (owner.0,)]);
    assert!(stops.create(owner, peer, Block).await.unwrap());
    let failing = ContactStopsService::new(
        uow.clone(),
        PgConversationRepository,
        UserService::new(PgUserRepository::new(fx.pool.clone())),
        SyncService::new(uow, PgSyncRepository),
        FailOutbox,
    );
    assert!(failing.remove(owner, peer, Block).await.is_err());
    let count: (i64,) = sqlx::query_as(
        "SELECT count(*) FROM contact_stops WHERE from_user = $1 AND to_user = $2 AND reason = 'block'",
    )
    .bind(owner.0)
    .bind(peer.0)
    .fetch_one(&fx.pool)
    .await
    .unwrap();
    assert_eq!(count.0, 1);
    let count: (i64,) =
        sqlx::query_as("SELECT count(*) FROM user_events WHERE event_type = 'contact.changed'")
            .fetch_one(&fx.pool)
            .await
            .unwrap();
    assert_eq!(count.0, 3);
    assert!(stops.create(owner, peer, Ended).await.unwrap());
    assert!(stops.create(peer, owner, Block).await.unwrap());
    assert!(stops.remove(owner, peer, Block).await.unwrap());
    let remaining: Vec<(Uuid, Uuid, String)> = sqlx::query_as(
        "SELECT from_user, to_user, reason FROM contact_stops
         WHERE (from_user = $1 AND to_user = $2) OR (from_user = $2 AND to_user = $1)",
    )
    .bind(owner.0)
    .bind(peer.0)
    .fetch_all(&fx.pool)
    .await
    .unwrap();
    assert_eq!(remaining.len(), 2);
    assert!(remaining.contains(&(owner.0, peer.0, "ended".into())));
    assert!(remaining.contains(&(peer.0, owner.0, "block".into())));
    fx.pool.close().await;
}

#[tokio::test]
async fn http_block_unblock_and_limit() {
    let logs = LogBuffer::default();
    tracing::subscriber::set_global_default(
        tracing_subscriber::fmt()
            .with_ansi(false)
            .with_writer(logs.clone())
            .finish(),
    )
    .unwrap();

    let fx = Fixture::start().await;
    let owner = fx.user("owner_1").await;
    let peer = fx.user("peer_1").await;
    let untouched = fx.user("peer_4").await;
    let unverified = fx.user("peer_2").await;
    let deleted = fx.user("peer_3").await;
    let tester = fx.user("tester_1").await;
    let racer = fx.user("racer_1").await;
    let limited = fx.user("limited_1").await;
    let disabled_user = fx.user("disabled_1").await;
    sqlx::query("UPDATE users SET email_verified_at = NULL WHERE id = $1")
        .bind(unverified.0)
        .execute(&fx.pool)
        .await
        .unwrap();
    common::delete_user(&fx.pool, deleted).await.unwrap();

    let (owner_token, _) = fx.bearer(owner).await;
    let (peer_token, _) = fx.bearer(peer).await;
    let (tester_token, _) = fx.bearer(tester).await;
    let (racer_token, _) = fx.bearer(racer).await;
    let (limited_token, _) = fx.bearer(limited).await;
    let (disabled_token, _) = fx.bearer(disabled_user).await;

    let disabled_server = fx.spawn_http(false).await;
    let server = fx.spawn_http(true).await;

    let (status, opened) = request(
        server.address,
        Some(&owner_token),
        "POST",
        "/v1/conversations/direct",
        r#"{"handle":"peer_1"}"#,
    )
    .await;
    assert_eq!(status, 201);
    let chat_id = opened["conversation"]["id"].as_str().unwrap();
    assert_eq!(opened["conversation"]["contact_state"]["can_block"], true);
    let single = format!("/v1/conversations/{chat_id}");
    for (addr, expected) in [(server.address, true), (disabled_server.address, false)] {
        let (_, opened) = request(
            addr,
            Some(&owner_token),
            "POST",
            "/v1/conversations/direct",
            r#"{"handle":"peer_1"}"#,
        )
        .await;
        assert_eq!(
            opened["conversation"]["contact_state"]["can_block"],
            expected
        );
        let (_, listed) = get(addr, Some(&owner_token), "/v1/conversations").await;
        assert_eq!(
            listed["conversations"][0]["contact_state"]["can_block"],
            expected
        );
        let (_, read) = get(addr, Some(&owner_token), &single).await;
        assert_eq!(read["conversation"]["contact_state"]["can_block"], expected);
    }

    let peer_path = format!("/v1/contacts/{peer}/block");
    assert_eq!(
        request(server.address, None, "PUT", &peer_path, "").await.0,
        401
    );
    assert_eq!(
        request(server.address, None, "DELETE", &peer_path, "")
            .await
            .0,
        401
    );
    assert_eq!(block(server.address, &owner_token, owner).await, 400);
    assert_eq!(
        request(
            server.address,
            Some(&owner_token),
            "PUT",
            "/v1/contacts/invalid/block",
            ""
        )
        .await
        .0,
        400
    );
    assert_eq!(unblock(server.address, &owner_token, owner).await, 400);
    assert_eq!(
        request(
            server.address,
            Some(&owner_token),
            "DELETE",
            "/v1/contacts/invalid/block",
            ""
        )
        .await
        .0,
        400
    );
    let missing_id = UserId(Uuid::now_v7());
    assert_eq!(block(server.address, &owner_token, missing_id).await, 404);
    for id in [unverified, deleted] {
        let path = format!("/v1/contacts/{id}/block");
        let (status, body) = request(server.address, Some(&owner_token), "PUT", &path, "").await;
        assert_eq!(status, 404);
        assert!(!body.to_string().contains(&id.to_string()));
    }
    assert_eq!(unblock(server.address, &owner_token, missing_id).await, 204);
    for _ in 0..22 {
        assert_eq!(block(server.address, &owner_token, peer).await, 204);
    }
    assert_eq!(unblock(server.address, &owner_token, peer).await, 429);
    assert_eq!(block(server.address, &peer_token, owner).await, 204);
    assert!(fx.stops.create(owner, peer, Ended).await.unwrap());
    assert_eq!(
        block(disabled_server.address, &owner_token, untouched).await,
        404
    );
    let absent: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM contact_stops WHERE from_user = $1 AND to_user = $2",
    )
    .bind(owner.0)
    .bind(untouched.0)
    .fetch_one(&fx.pool)
    .await
    .unwrap();
    assert_eq!(absent, 0);
    assert_eq!(
        block(disabled_server.address, &owner_token, peer).await,
        404
    );
    assert_eq!(
        unblock(disabled_server.address, &owner_token, peer).await,
        204
    );
    assert_eq!(
        unblock(disabled_server.address, &owner_token, peer).await,
        204
    );
    let remaining: Vec<(Uuid, Uuid, String)> = sqlx::query_as(
        "SELECT from_user, to_user, reason FROM contact_stops
         WHERE (from_user = $1 AND to_user = $2) OR (from_user = $2 AND to_user = $1)",
    )
    .bind(owner.0)
    .bind(peer.0)
    .fetch_all(&fx.pool)
    .await
    .unwrap();
    assert_eq!(remaining.len(), 2);
    assert!(remaining.contains(&(owner.0, peer.0, "ended".into())));
    assert!(remaining.contains(&(peer.0, owner.0, "block".into())));

    let tester_path = format!("/v1/contacts/{peer}/block");
    assert!(fx.stops.create(tester, peer, Block).await.unwrap());
    for method in ["PUT", "DELETE"] {
        for (body, chunked, oversized) in
            [("x", false, false), ("x", true, false), ("x", false, true)]
        {
            let (status, response) = request_body(
                server.address,
                Some(&tester_token),
                method,
                &tester_path,
                body,
                chunked,
                oversized,
            )
            .await;
            assert_eq!(status, 400);
            assert_eq!(response["code"], "invalid_request");
            let count: i64 = sqlx::query_scalar(
                "SELECT count(*) FROM contact_stops
                 WHERE from_user = $1 AND to_user = $2 AND reason = 'block'",
            )
            .bind(tester.0)
            .bind(peer.0)
            .fetch_one(&fx.pool)
            .await
            .unwrap();
            assert_eq!(count, 1);
        }
        let (status, response) = request(
            server.address,
            Some(&tester_token),
            method,
            "/v1/contacts/%FF/block",
            "",
        )
        .await;
        assert_eq!(status, 400);
        assert_eq!(response["code"], "invalid_request");
    }
    for id in [unverified, deleted] {
        sqlx::query(
            "INSERT INTO contact_stops (from_user, to_user, reason) VALUES ($1, $2, 'block')",
        )
        .bind(tester.0)
        .bind(id.0)
        .execute(&fx.pool)
        .await
        .unwrap();
        assert_eq!(unblock(server.address, &tester_token, id).await, 204);
        let count: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM contact_stops WHERE from_user = $1 AND to_user = $2",
        )
        .bind(tester.0)
        .bind(id.0)
        .fetch_one(&fx.pool)
        .await
        .unwrap();
        assert_eq!(count, 0);
    }

    assert!(fx.stops.create(limited, peer, Block).await.unwrap());
    for _ in 0..30 {
        assert_eq!(
            request(
                server.address,
                Some(&limited_token),
                "PUT",
                "/v1/contacts/invalid/block",
                ""
            )
            .await
            .0,
            400
        );
    }
    for method in ["PUT", "DELETE"] {
        for (body, oversized) in [("", false), ("x", true)] {
            let (status, response) = request_body(
                server.address,
                Some(&limited_token),
                method,
                &tester_path,
                body,
                false,
                oversized,
            )
            .await;
            assert_eq!(status, 429);
            assert_eq!(response["code"], "rate_limited");
            let count: i64 = sqlx::query_scalar(
                "SELECT count(*) FROM contact_stops
                 WHERE from_user = $1 AND to_user = $2 AND reason = 'block'",
            )
            .bind(limited.0)
            .bind(peer.0)
            .fetch_one(&fx.pool)
            .await
            .unwrap();
            assert_eq!(count, 1);
        }
    }
    for _ in 0..30 {
        assert_eq!(
            block(disabled_server.address, &disabled_token, peer).await,
            404
        );
    }
    let (status, response) = request(
        disabled_server.address,
        Some(&disabled_token),
        "PUT",
        &tester_path,
        "",
    )
    .await;
    assert_eq!(status, 429);
    assert_eq!(response["code"], "rate_limited");

    let fake_server = fx
        .spawn_router(http::contact_stops_router(
            fx.state(true),
            Arc::new(MissingStops),
        ))
        .await;
    for (method, expected, code) in [("PUT", 404, "not_found"), ("DELETE", 401, "unauthorized")] {
        let (status, response) = request(
            fake_server.address,
            Some(&tester_token),
            method,
            &tester_path,
            "",
        )
        .await;
        assert_eq!(status, expected);
        assert_eq!(response["code"], code);
    }
    fake_server.stop().await;

    let (status, _) = request(
        server.address,
        Some(&racer_token),
        "POST",
        "/v1/conversations/direct",
        r#"{"handle":"peer_1"}"#,
    )
    .await;
    assert_eq!(status, 201);
    let mut previous = 0_i64;
    for _ in 0..8 {
        let before_events: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM user_events WHERE user_id = $1 AND event_type = 'contact.changed'",
        )
        .bind(racer.0)
        .fetch_one(&fx.pool)
        .await
        .unwrap();
        let before_wakes: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM outbox_events WHERE user_id = $1 AND topic = 'wake'",
        )
        .bind(racer.0)
        .fetch_one(&fx.pool)
        .await
        .unwrap();
        let (put, delete) = tokio::join!(
            block(server.address, &racer_token, peer),
            unblock(server.address, &racer_token, peer),
        );
        assert_eq!(put, 204);
        assert_eq!(delete, 204);
        let current: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM contact_stops
             WHERE from_user = $1 AND to_user = $2 AND reason = 'block'",
        )
        .bind(racer.0)
        .bind(peer.0)
        .fetch_one(&fx.pool)
        .await
        .unwrap();
        let events: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM user_events WHERE user_id = $1 AND event_type = 'contact.changed'",
        )
        .bind(racer.0)
        .fetch_one(&fx.pool)
        .await
        .unwrap();
        let wakes: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM outbox_events WHERE user_id = $1 AND topic = 'wake'",
        )
        .bind(racer.0)
        .fetch_one(&fx.pool)
        .await
        .unwrap();
        let changes = if current == previous { 2 } else { 1 };
        assert_eq!(events - before_events, changes);
        assert_eq!(wakes - before_wakes, changes);
        previous = current;
    }

    let fail_uow = PgUnitOfWork::new(fx.pool.clone());
    let failing_stops = Arc::new(ContactStopsService::new(
        fail_uow.clone(),
        PgConversationRepository,
        UserService::new(PgUserRepository::new(fx.pool.clone())),
        SyncService::new(fail_uow, PgSyncRepository),
        FailOutbox,
    ));
    let fail_server = fx
        .spawn_router(http::contact_stops_router(fx.state(true), failing_stops))
        .await;
    let before: i64 =
        sqlx::query_scalar("SELECT count(*) FROM user_events WHERE event_type = 'contact.changed'")
            .fetch_one(&fx.pool)
            .await
            .unwrap();
    let (status, body) = request(
        fail_server.address,
        Some(&owner_token),
        "PUT",
        &peer_path,
        "",
    )
    .await;
    assert_eq!(status, 500);
    assert_eq!(body["code"], "internal");
    let after: i64 =
        sqlx::query_scalar("SELECT count(*) FROM user_events WHERE event_type = 'contact.changed'")
            .fetch_one(&fx.pool)
            .await
            .unwrap();
    assert_eq!(before, after);
    let blocks: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM contact_stops
         WHERE from_user = $1 AND to_user = $2 AND reason = 'block'",
    )
    .bind(owner.0)
    .bind(peer.0)
    .fetch_one(&fx.pool)
    .await
    .unwrap();
    assert_eq!(blocks, 0);
    fail_server.stop().await;

    let captured = logs.captured();
    assert!(captured.contains("/v1/contacts/{user_id}/block"));
    for id in [owner, peer, untouched, unverified, deleted] {
        assert!(!captured.contains(&id.to_string()));
    }
    disabled_server.stop().await;
    server.stop().await;
    fx.pool.close().await;
}
