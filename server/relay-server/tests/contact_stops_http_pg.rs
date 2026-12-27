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
    async fn report_chat(
        &self,
        _: UserId,
        _: relay_domain::ConversationId,
        _: relay_protocol::taste::ReportReason,
    ) -> Result<bool, ConversationsError> {
        Err(ConversationsError::NotFound)
    }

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

    let log_owner = fx.user("report_log_owner").await;
    let log_peer = fx.user("report_log_peer").await;
    let (log_token, _) = fx.bearer(log_owner).await;
    let (_, log_chat) = request(
        server.address,
        Some(&log_token),
        "POST",
        "/v1/conversations/direct",
        r#"{"handle":"report_log_peer"}"#,
    )
    .await;
    let log_id = log_chat["conversation"]["id"].as_str().unwrap();
    let report_path = format!("/v1/conversations/{log_id}/report");
    assert_eq!(
        request(
            server.address,
            Some(&log_token),
            "POST",
            &report_path,
            r#"{"reason":"underage"}"#
        )
        .await
        .0,
        200
    );
    let captured = logs.captured();
    for private in [
        log_owner.to_string(),
        log_peer.to_string(),
        log_id.to_owned(),
        "report_log_peer".to_owned(),
        "underage".to_owned(),
    ] {
        assert!(!captured.contains(&private));
    }
    assert!(captured.contains("/v1/contacts/{user_id}/block"));
    assert!(captured.contains("/v1/conversations/{id}/report"));
    for id in [owner, peer, untouched, unverified, deleted] {
        assert!(!captured.contains(&id.to_string()));
    }
    disabled_server.stop().await;
    server.stop().await;
    fx.pool.close().await;
}

#[tokio::test]
async fn chat_report_is_atomic_private_and_repeatable() {
    use relay_protocol::taste::ReportReason;
    let fx = Fixture::start().await;
    let owner = fx.user("report_owner").await;
    let peer = fx.user("report_peer").await;
    let outsider = fx.user("report_outsider").await;
    let unverified = fx.user("report_unverified").await;
    let revoked = fx.user("report_revoked").await;
    let deleted_caller = fx.user("report_deleted_caller").await;
    let (revoked_token, revoked_device) = fx.bearer(revoked).await;
    let (deleted_token, _) = fx.bearer(deleted_caller).await;
    sqlx::query("UPDATE devices SET revoked_at = now() WHERE id = $1")
        .bind(revoked_device.0)
        .execute(&fx.pool)
        .await
        .unwrap();
    common::delete_user(&fx.pool, deleted_caller).await.unwrap();
    let (owner_token, _) = fx.bearer(owner).await;
    let (outsider_token, _) = fx.bearer(outsider).await;
    let server = fx.spawn_http(true).await;
    let disabled = fx.spawn_http(false).await;
    let (_, opened) = request(
        server.address,
        Some(&owner_token),
        "POST",
        "/v1/conversations/direct",
        r#"{"handle":"report_peer"}"#,
    )
    .await;
    let chat: relay_domain::ConversationId = opened["conversation"]["id"]
        .as_str()
        .unwrap()
        .parse()
        .unwrap();
    let path = format!("/v1/conversations/{chat}/report");
    let body = r#"{"reason":"spam"}"#;
    let (_, unverified_chat) = request(
        server.address,
        Some(&owner_token),
        "POST",
        "/v1/conversations/direct",
        r#"{"handle":"report_unverified"}"#,
    )
    .await;
    let unverified_chat: relay_domain::ConversationId = unverified_chat["conversation"]["id"]
        .as_str()
        .unwrap()
        .parse()
        .unwrap();
    sqlx::query("UPDATE users SET email_verified_at = NULL WHERE id = $1")
        .bind(unverified.0)
        .execute(&fx.pool)
        .await
        .unwrap();
    let unverified_reply = request(
        server.address,
        Some(&owner_token),
        "POST",
        &format!("/v1/conversations/{unverified_chat}/report"),
        body,
    )
    .await;
    assert_eq!(
        unverified_reply,
        (200, serde_json::json!({"blocked": false}))
    );
    let saved: i64 =
        sqlx::query_scalar("SELECT count(*) FROM chat_reports WHERE conversation_id = $1")
            .bind(unverified_chat.0)
            .fetch_one(&fx.pool)
            .await
            .unwrap();
    assert_eq!(saved, 1);
    sqlx::query("UPDATE users SET email_verified_at = now() WHERE id = $1")
        .bind(unverified.0)
        .execute(&fx.pool)
        .await
        .unwrap();
    assert!(fx.stops.create(owner, unverified, Block).await.unwrap());
    sqlx::query("UPDATE users SET email_verified_at = NULL WHERE id = $1")
        .bind(unverified.0)
        .execute(&fx.pool)
        .await
        .unwrap();
    let reply = request(
        server.address,
        Some(&owner_token),
        "POST",
        &format!("/v1/conversations/{unverified_chat}/report"),
        body,
    )
    .await;
    assert_eq!(reply, (200, serde_json::json!({"blocked": true})));
    let still_blocked: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM contact_stops WHERE from_user = $1 AND to_user = $2 AND reason = 'block')")
        .bind(owner.0).bind(unverified.0).fetch_one(&fx.pool).await.unwrap();
    assert!(still_blocked);
    for token in [
        None,
        Some("invalid"),
        Some(revoked_token.as_str()),
        Some(deleted_token.as_str()),
    ] {
        assert_eq!(
            request(server.address, token, "POST", &path, body).await.0,
            401
        );
    }
    assert_eq!(
        request(disabled.address, Some(&owner_token), "POST", &path, body)
            .await
            .0,
        404
    );
    let foreign = request(server.address, Some(&outsider_token), "POST", &path, body).await;
    let unknown = request(
        server.address,
        Some(&outsider_token),
        "POST",
        &format!("/v1/conversations/{}/report", Uuid::now_v7()),
        body,
    )
    .await;
    assert_eq!(foreign, unknown);
    assert_eq!(foreign.0, 404);
    for _ in 0..8 {
        assert_eq!(
            request(server.address, Some(&outsider_token), "POST", &path, body)
                .await
                .0,
            404
        );
    }
    assert_eq!(
        request(server.address, Some(&outsider_token), "POST", &path, body)
            .await
            .0,
        429
    );
    assert_eq!(
        request(
            server.address,
            Some(&owner_token),
            "POST",
            &path,
            r#"{"reason":"unknown"}"#
        )
        .await
        .0,
        400
    );
    assert!(fx.stops.create(peer, owner, Block).await.unwrap());
    let (a, b) = tokio::join!(
        request(server.address, Some(&owner_token), "POST", &path, body),
        request(server.address, Some(&owner_token), "POST", &path, body),
    );
    assert_eq!(a, (200, serde_json::json!({"blocked": true})));
    assert_eq!(a, b);
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM chat_reports WHERE reporter = $1 AND conversation_id = $2 AND handled_at IS NULL")
        .bind(owner.0).bind(chat.0).fetch_one(&fx.pool).await.unwrap();
    assert_eq!(count, 1);
    let events: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM user_events WHERE user_id = $1 AND conversation_id = $2 AND event_type = 'contact.changed'",
    )
    .bind(owner.0)
    .bind(chat.0)
    .fetch_one(&fx.pool)
    .await
    .unwrap();
    assert_eq!(events, 1);
    assert!(fx.stops.remove(owner, peer, Block).await.unwrap());
    assert!(
        fx.stops
            .report_chat(owner, chat, ReportReason::Threat)
            .await
            .unwrap()
    );
    let blocks: i64 = sqlx::query_scalar("SELECT count(*) FROM contact_stops WHERE from_user = $1 AND to_user = $2 AND reason = 'block'")
        .bind(owner.0).bind(peer.0).fetch_one(&fx.pool).await.unwrap();
    assert_eq!(blocks, 1);
    sqlx::query(
        "UPDATE chat_reports SET handled_at = now() WHERE reporter = $1 AND conversation_id = $2",
    )
    .bind(owner.0)
    .bind(chat.0)
    .execute(&fx.pool)
    .await
    .unwrap();
    assert!(
        fx.stops
            .report_chat(owner, chat, ReportReason::Other)
            .await
            .unwrap()
    );
    let count: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM chat_reports WHERE reporter = $1 AND conversation_id = $2",
    )
    .bind(owner.0)
    .bind(chat.0)
    .fetch_one(&fx.pool)
    .await
    .unwrap();
    assert_eq!(count, 2);
    assert!(fx.stops.remove(owner, peer, Block).await.unwrap());
    common::delete_user(&fx.pool, peer).await.unwrap();
    let (_, summary) = get(
        server.address,
        Some(&owner_token),
        &format!("/v1/conversations/{chat}"),
    )
    .await;
    assert_eq!(summary["conversation"]["peer"]["deleted"], true);
    assert_eq!(summary["conversation"]["contact_state"]["can_report"], true);
    sqlx::query(
        "UPDATE chat_reports SET handled_at = now() WHERE reporter = $1 AND conversation_id = $2",
    )
    .bind(owner.0)
    .bind(chat.0)
    .execute(&fx.pool)
    .await
    .unwrap();
    let events_before: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM user_events WHERE user_id = $1 AND event_type = 'contact.changed'",
    )
    .bind(owner.0)
    .fetch_one(&fx.pool)
    .await
    .unwrap();
    let deleted_reply = request(server.address, Some(&owner_token), "POST", &path, body).await;
    assert_eq!(deleted_reply, (200, serde_json::json!({"blocked": false})));
    let events_after: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM user_events WHERE user_id = $1 AND event_type = 'contact.changed'",
    )
    .bind(owner.0)
    .fetch_one(&fx.pool)
    .await
    .unwrap();
    assert_eq!(events_before, events_after);
    common::delete_user(&fx.pool, owner).await.unwrap();
    let count: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM chat_reports WHERE reporter = $1 AND conversation_id = $2",
    )
    .bind(owner.0)
    .bind(chat.0)
    .fetch_one(&fx.pool)
    .await
    .unwrap();
    assert_eq!(count, 3);
    disabled.stop().await;
    server.stop().await;
    fx.pool.close().await;
}

#[tokio::test]
async fn chat_report_storage_failure_rolls_back_block_and_event() {
    use relay_protocol::taste::ReportReason;
    let fx = Fixture::start().await;
    let owner = fx.user("rollback_owner").await;
    let peer = fx.user("rollback_peer").await;
    let uow = PgUnitOfWork::new(fx.pool.clone());
    let users = UserService::new(PgUserRepository::new(fx.pool.clone()));
    let (chat, _) = ConversationsService::new(uow, PgConversationRepository, UuidV7Generator)
        .open_direct(owner, peer, &users)
        .await
        .unwrap();
    sqlx::query("CREATE FUNCTION fail_chat_report() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN RAISE EXCEPTION 'refused'; END $$")
        .execute(&fx.pool).await.unwrap();
    sqlx::query("CREATE TRIGGER fail_chat_report BEFORE INSERT ON chat_reports FOR EACH ROW EXECUTE FUNCTION fail_chat_report()")
        .execute(&fx.pool).await.unwrap();
    assert!(
        fx.stops
            .report_chat(owner, chat.id, ReportReason::Spam)
            .await
            .is_err()
    );
    let blocks: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM contact_stops WHERE from_user = $1 AND to_user = $2",
    )
    .bind(owner.0)
    .bind(peer.0)
    .fetch_one(&fx.pool)
    .await
    .unwrap();
    let events: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM user_events WHERE user_id = $1 AND event_type = 'contact.changed'",
    )
    .bind(owner.0)
    .fetch_one(&fx.pool)
    .await
    .unwrap();
    let wakes: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM outbox_events WHERE user_id = $1 AND topic = 'wake'",
    )
    .bind(owner.0)
    .fetch_one(&fx.pool)
    .await
    .unwrap();
    assert_eq!((blocks, events, wakes), (0, 0, 0));
    fx.pool.close().await;
}

#[tokio::test]
async fn chat_report_races_unblock_and_account_deletion() {
    use relay_domain::SessionId;
    use relay_server::{
        infrastructure::postgres::deletion_jobs::PgDeletionJobs,
        modules::{
            auth::{AuthenticatedCaller, PasswordHasherPool},
            deletion::AccountDeletionService,
            users::Password,
        },
        transport::ws::{ConnectionRegistry, kicker::RegistryKicker},
    };
    use std::time::Duration;

    let fx = Fixture::start().await;
    let server = fx.spawn_http(true).await;
    let hash = PasswordHasherPool::new(2)
        .hash(Password::parse("correct-password").unwrap())
        .await
        .unwrap();
    tokio::time::timeout(Duration::from_secs(60), async {
        for n in 0..5 {
            let owner = fx.user(&format!("race_owner_{n}")).await;
            let peer = fx.user(&format!("race_peer_{n}")).await;
            sqlx::query("UPDATE users SET password_hash = $1 WHERE id = $2")
                .bind(&hash).bind(peer.0).execute(&fx.pool).await.unwrap();
            let (owner_token, _) = fx.bearer(owner).await;
            let (_, peer_device) = fx.bearer(peer).await;
            let session: Uuid = sqlx::query_scalar("SELECT id FROM sessions WHERE device_id = $1")
                .bind(peer_device.0).fetch_one(&fx.pool).await.unwrap();
            let caller = AuthenticatedCaller { user_id: peer, device_id: peer_device, session_id: SessionId(session) };
            let (_, opened) = request(server.address, Some(&owner_token), "POST", "/v1/conversations/direct",
                &format!(r#"{{"handle":"race_peer_{n}"}}"#)).await;
            let chat = opened["conversation"]["id"].as_str().unwrap();
            let path = format!("/v1/conversations/{chat}/report");
            assert!(fx.stops.create(owner, peer, Block).await.unwrap());
            let deletion = AccountDeletionService {
                auth: fx.auth.clone(),
                uow: PgUnitOfWork::new(fx.pool.clone()),
                users: PgUserRepository::new(fx.pool.clone()),
                jobs: PgDeletionJobs(fx.pool.clone()),
                kicker: RegistryKicker::new(ConnectionRegistry::default()),
                wake: Arc::new(tokio::sync::Notify::new()),
            };
            let (report, unblocked, deleted) = tokio::join!(
                request(server.address, Some(&owner_token), "POST", &path, r#"{"reason":"spam"}"#),
                unblock(server.address, &owner_token, peer),
                deletion.delete_account(caller, Password::parse("correct-password").unwrap()),
            );
            assert_eq!(report.0, 200);
            assert_eq!(unblocked, 204);
            assert!(deleted.is_ok());
            let count: i64 = sqlx::query_scalar("SELECT count(*) FROM chat_reports WHERE reporter = $1 AND reported = $2 AND handled_at IS NULL")
                .bind(owner.0).bind(peer.0).fetch_one(&fx.pool).await.unwrap();
            assert_eq!(count, 1);
        }
    }).await.expect("report, unblock and deletion deadlocked");
    server.stop().await;
    fx.pool.close().await;
}
