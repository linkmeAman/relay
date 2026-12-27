#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Real HTTP + PostgreSQL integration tests for `GET /v1/contacts/blocked` (ADR-063).

#[path = "common/database.rs"]
mod database;

mod common;
#[path = "common/contact_stops.rs"]
mod common_stops;

use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use common_stops::{Fixture, LogBuffer, block, get, request, unblock};
use relay_domain::UserId;
use relay_server::modules::conversations::ContactStopReason::Ended;
use serde_json::{Value, json};
use sqlx::PgPool;
use std::net::SocketAddr;
use time::OffsetDateTime;

async fn get_blocked(address: SocketAddr, token: Option<&str>, query: &str) -> (u16, Value) {
    let path = if query.is_empty() {
        "/v1/contacts/blocked".to_owned()
    } else {
        format!("/v1/contacts/blocked?{query}")
    };
    get(address, token, &path).await
}

async fn set_block_time(pool: &PgPool, from: UserId, to: UserId, ts: &str) {
    sqlx::query(
        "UPDATE contact_stops SET created_at = $3::timestamptz
         WHERE from_user = $1 AND to_user = $2 AND reason = 'block'",
    )
    .bind(from.0)
    .bind(to.0)
    .bind(ts)
    .execute(pool)
    .await
    .unwrap();
}

fn ids_from(body: &Value) -> Vec<String> {
    body["people"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["user_id"].as_str().unwrap().to_owned())
        .collect()
}

#[tokio::test(flavor = "current_thread")]
async fn empty_list_scope_filtering_chatless_and_no_pii_logs() {
    // Isolate from sibling tests so no unsubscribed thread caches `trace_route` as disabled.
    const CHILD: &str = "RELAY_LOG_TEST_CHILD";
    if std::env::var_os(CHILD).is_none() {
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "empty_list_scope_filtering_chatless_and_no_pii_logs",
                "--nocapture",
            ])
            .env(CHILD, "1")
            .output()
            .unwrap();
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert!(
            output.status.success() && stdout.contains("test result: ok. 1 passed"),
            "test failed in isolated process:\nstdout: {stdout}\nstderr: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        return;
    }

    let logs = LogBuffer::default();
    let _guard = tracing::subscriber::set_default(
        tracing_subscriber::fmt()
            .with_ansi(false)
            .with_writer(logs.clone())
            .finish(),
    );
    let fx = Fixture::start().await;
    let server = fx.spawn_http(true).await;

    let caller = fx.user("caller_scope").await;
    let peer_chat = fx.user("peer_chat").await;
    let peer_chatless = fx.user("peer_chatless").await;
    let peer_ended = fx.user("peer_ended").await;
    let peer_inbound = fx.user("peer_inbound").await;
    let other_user = fx.user("other_user").await;
    let other_target = fx.user("other_target").await;

    let (caller_token, _) = fx.bearer(caller).await;
    let (inbound_token, _) = fx.bearer(peer_inbound).await;
    let (other_token, _) = fx.bearer(other_user).await;

    let (status, body) = get_blocked(server.address, Some(&caller_token), "").await;
    assert_eq!(status, 200);
    assert_eq!(body, json!({"people": []}));

    let (status, _) = request(
        server.address,
        Some(&caller_token),
        "POST",
        "/v1/conversations/direct",
        r#"{"handle":"peer_chat"}"#,
    )
    .await;
    assert_eq!(status, 201);
    assert_eq!(block(server.address, &caller_token, peer_chat).await, 204);
    assert_eq!(
        block(server.address, &caller_token, peer_chatless).await,
        204
    );
    assert!(fx.stops.create(caller, peer_ended, Ended).await.unwrap());
    assert_eq!(block(server.address, &inbound_token, caller).await, 204);
    assert_eq!(block(server.address, &other_token, other_target).await, 204);

    set_block_time(&fx.pool, caller, peer_chat, "2026-12-20T10:00:00Z").await;
    set_block_time(&fx.pool, caller, peer_chatless, "2026-12-20T11:00:00Z").await;

    let (status, body) = get_blocked(server.address, Some(&caller_token), "").await;
    assert_eq!(status, 200);
    assert_eq!(
        body,
        json!({
            "people": [
                { "user_id": peer_chatless.to_string(), "handle": "", "name_hidden": true },
                { "user_id": peer_chat.to_string(), "handle": "peer_chat" }
            ]
        })
    );

    let (status, p1) = get_blocked(server.address, Some(&caller_token), "limit=1").await;
    assert_eq!(status, 200);
    let valid_cursor = p1["next_cursor"].as_str().unwrap().to_owned();
    let (status, p2) = get_blocked(
        server.address,
        Some(&caller_token),
        &format!("limit=1&cursor={valid_cursor}"),
    )
    .await;
    assert_eq!(status, 200);
    assert_eq!(ids_from(&p2), vec![peer_chat.to_string()]);

    let bad_cursor = "bad_cursor_no_log_leak";
    let (status, err) = get_blocked(
        server.address,
        Some(&caller_token),
        &format!("cursor={bad_cursor}"),
    )
    .await;
    assert_eq!(status, 400);
    assert_eq!(err["code"], "invalid_request");

    let captured = logs.captured();
    assert!(captured.contains("/v1/contacts/blocked"));
    for secret in [
        caller.to_string(),
        peer_chat.to_string(),
        peer_chatless.to_string(),
        "peer_chat".to_owned(),
        "peer_chatless".to_owned(),
        valid_cursor,
        bad_cursor.to_owned(),
    ] {
        assert!(!captured.contains(&secret), "log leaked {secret}");
    }

    server.stop().await;
    fx.pool.close().await;
}

#[tokio::test]
async fn equal_time_tie_break_and_three_pages_without_gap_or_repeat() {
    let fx = Fixture::start().await;
    let server = fx.spawn_http(true).await;

    let caller = fx.user("caller_order").await;
    let (token, _) = fx.bearer(caller).await;

    let u_tie_small = fx
        .user_with_id(
            UserId("019b0000-0000-7000-8000-000000000001".parse().unwrap()),
            "tie_small",
        )
        .await;
    let u_tie_mid = fx
        .user_with_id(
            UserId("019b0000-0000-7000-8000-000000000002".parse().unwrap()),
            "tie_mid",
        )
        .await;
    let u_tie_large = fx
        .user_with_id(
            UserId("019b0000-0000-7000-8000-000000000003".parse().unwrap()),
            "tie_large",
        )
        .await;
    let u_newer = fx.user("newer_user").await;
    let u_older = fx.user("older_user").await;

    // Insert ties out of UUID order to catch insertion-order or descending-ID bugs.
    for u in [u_tie_mid, u_tie_large, u_tie_small, u_newer, u_older] {
        assert_eq!(block(server.address, &token, u).await, 204);
    }
    set_block_time(&fx.pool, caller, u_newer, "2026-12-20T13:00:00Z").await;
    for u in [u_tie_small, u_tie_mid, u_tie_large] {
        set_block_time(&fx.pool, caller, u, "2026-12-20T12:00:00.123456Z").await;
    }
    set_block_time(&fx.pool, caller, u_older, "2026-12-20T12:00:00.123455Z").await;

    let (s1, p1) = get_blocked(server.address, Some(&token), "limit=2").await;
    assert_eq!(s1, 200);
    let c1 = p1["next_cursor"].as_str().unwrap().to_owned();

    let (s2, p2) = get_blocked(
        server.address,
        Some(&token),
        &format!("limit=2&cursor={c1}"),
    )
    .await;
    assert_eq!(s2, 200);
    let c2 = p2["next_cursor"].as_str().unwrap().to_owned();

    let (s3, p3) = get_blocked(
        server.address,
        Some(&token),
        &format!("limit=2&cursor={c2}"),
    )
    .await;
    assert_eq!(s3, 200);
    assert!(p3.get("next_cursor").is_none());

    assert_eq!(
        ids_from(&p1),
        vec![u_newer.to_string(), u_tie_small.to_string()]
    );
    assert_eq!(
        ids_from(&p2),
        vec![u_tie_mid.to_string(), u_tie_large.to_string()]
    );
    assert_eq!(ids_from(&p3), vec![u_older.to_string()]);

    server.stop().await;
    fx.pool.close().await;
}

#[tokio::test]
async fn add_remove_and_unblocked_cursor_between_pages() {
    let fx = Fixture::start().await;
    let server = fx.spawn_http(true).await;

    let caller = fx.user("caller_mut").await;
    let (token, _) = fx.bearer(caller).await;
    let p0 = fx.user("mut_0").await;
    let p1 = fx.user("mut_1").await;
    let p2 = fx.user("mut_2").await;
    let p3 = fx.user("mut_3").await;
    let p4 = fx.user("mut_4").await;

    for (u, ts) in [
        (p1, "2026-12-20T14:00:00Z"),
        (p2, "2026-12-20T13:00:00Z"),
        (p3, "2026-12-20T12:00:00Z"),
        (p4, "2026-12-20T11:00:00Z"),
    ] {
        assert_eq!(block(server.address, &token, u).await, 204);
        set_block_time(&fx.pool, caller, u, ts).await;
    }

    // 1. Add a newer block (p0) between page 1 and page 2: page 2 must not repeat p2.
    let (_, page1) = get_blocked(server.address, Some(&token), "limit=2").await;
    assert_eq!(ids_from(&page1), vec![p1.to_string(), p2.to_string()]);
    let cursor_p3 = page1["next_cursor"].as_str().unwrap().to_owned();

    assert_eq!(block(server.address, &token, p0).await, 204);
    set_block_time(&fx.pool, caller, p0, "2026-12-20T15:00:00Z").await;

    let (status, page2) = get_blocked(
        server.address,
        Some(&token),
        &format!("limit=2&cursor={cursor_p3}"),
    )
    .await;
    assert_eq!(status, 200);
    assert_eq!(ids_from(&page2), vec![p3.to_string(), p4.to_string()]);
    assert!(page2.get("next_cursor").is_none());

    // 2. Remove an earlier block (p0) between page 1 and page 2: page 2 must not skip p2.
    let (_, page1_with_p0) = get_blocked(server.address, Some(&token), "limit=2").await;
    assert_eq!(
        ids_from(&page1_with_p0),
        vec![p0.to_string(), p1.to_string()]
    );
    let cursor_p2 = page1_with_p0["next_cursor"].as_str().unwrap().to_owned();

    assert_eq!(unblock(server.address, &token, p0).await, 204);

    let (status, page2_after_del) = get_blocked(
        server.address,
        Some(&token),
        &format!("limit=2&cursor={cursor_p2}"),
    )
    .await;
    assert_eq!(status, 200);
    assert_eq!(
        ids_from(&page2_after_del),
        vec![p2.to_string(), p3.to_string()]
    );
    let cursor_p4 = page2_after_del["next_cursor"].as_str().unwrap().to_owned();

    // 3. Unblock the cursor's own person (p3) between page 1 and page 2: cursor never fails.
    assert_eq!(unblock(server.address, &token, p3).await, 204);
    let (status, page_after_unblocked_cursor) = get_blocked(
        server.address,
        Some(&token),
        &format!("limit=2&cursor={cursor_p3}"),
    )
    .await;
    assert_eq!(status, 200);
    assert_eq!(ids_from(&page_after_unblocked_cursor), vec![p4.to_string()]);
    assert!(page_after_unblocked_cursor.get("next_cursor").is_none());

    // 4. Unblock the last person (p4) when cursor points to p4: returns empty and ends cleanly.
    assert_eq!(unblock(server.address, &token, p4).await, 204);
    let (status, tail) = get_blocked(
        server.address,
        Some(&token),
        &format!("limit=2&cursor={cursor_p4}"),
    )
    .await;
    assert_eq!(status, 200);
    assert_eq!(tail, json!({"people": []}));

    server.stop().await;
    fx.pool.close().await;
}

#[tokio::test]
async fn deleted_person_is_excluded_even_when_making_page_shorter() {
    let fx = Fixture::start().await;
    let server = fx.spawn_http(true).await;

    let caller = fx.user("caller_del").await;
    let (token, _) = fx.bearer(caller).await;

    let u1 = fx.user("del_1").await;
    let u2 = fx.user("del_2").await;
    let u3 = fx.user("del_3").await;
    let u4 = fx.user("del_4").await;

    for (u, ts) in [
        (u1, "2026-12-20T14:00:00Z"),
        (u2, "2026-12-20T13:00:00Z"),
        (u3, "2026-12-20T12:00:00Z"),
        (u4, "2026-12-20T11:00:00Z"),
    ] {
        assert_eq!(block(server.address, &token, u).await, 204);
        set_block_time(&fx.pool, caller, u, ts).await;
    }

    // Delete u2 before reading page 1: SQL must skip u2 before LIMIT so page 1 has [u1, u3].
    common::delete_user(&fx.pool, u2).await.unwrap();

    let (s1, p1) = get_blocked(server.address, Some(&token), "limit=2").await;
    assert_eq!(s1, 200);
    assert_eq!(ids_from(&p1), vec![u1.to_string(), u3.to_string()]);
    let cursor_u4 = p1["next_cursor"].as_str().unwrap().to_owned();

    // Also delete u4 before reading page 2: page 2 becomes shorter (0 items) and ends.
    common::delete_user(&fx.pool, u4).await.unwrap();

    let (s2, p2) = get_blocked(
        server.address,
        Some(&token),
        &format!("limit=2&cursor={cursor_u4}"),
    )
    .await;
    assert_eq!(s2, 200);
    assert_eq!(p2, json!({"people": []}));

    // Delete u3 so page 1 itself is shorter than limit=2 (only [u1]) and ends.
    common::delete_user(&fx.pool, u3).await.unwrap();

    let (s_short, p_short) = get_blocked(server.address, Some(&token), "limit=2").await;
    assert_eq!(s_short, 200);
    assert_eq!(ids_from(&p_short), vec![u1.to_string()]);
    assert!(p_short.get("next_cursor").is_none());

    server.stop().await;
    fx.pool.close().await;
}

#[tokio::test]
async fn limits_cursors_auth_and_switch_off() {
    let fx = Fixture::start().await;
    let server = fx.spawn_http(true).await;
    let disabled_server = fx.spawn_http(false).await;

    let caller = fx.user("caller_bounds").await;
    let (token, device) = fx.bearer(caller).await;
    let other = fx.user("other_bounds").await;
    let (other_token, _) = fx.bearer(other).await;

    // Seed 101 blocked users directly in PostgreSQL so limit=1, default 50, and limit=100 are exercised.
    let base = OffsetDateTime::parse(
        "2026-12-20T00:00:00Z",
        &time::format_description::well_known::Rfc3339,
    )
    .unwrap();
    for i in 0..101_i64 {
        let target = fx.user(&format!("target_{i:03}")).await;
        sqlx::query(
            "INSERT INTO contact_stops (from_user, to_user, reason, created_at)
             VALUES ($1, $2, 'block', $3)",
        )
        .bind(caller.0)
        .bind(target.0)
        .bind(base + time::Duration::seconds(i))
        .execute(&fx.pool)
        .await
        .unwrap();
    }

    let (status, default_page) = get_blocked(server.address, Some(&token), "").await;
    assert_eq!(status, 200);
    assert_eq!(default_page["people"].as_array().unwrap().len(), 50);
    assert!(default_page["next_cursor"].as_str().is_some());

    let (status, one_page) = get_blocked(server.address, Some(&token), "limit=1").await;
    assert_eq!(status, 200);
    assert_eq!(one_page["people"].as_array().unwrap().len(), 1);
    assert!(one_page["next_cursor"].as_str().is_some());

    let (status, page_100) = get_blocked(server.address, Some(&token), "limit=100").await;
    assert_eq!(status, 200);
    assert_eq!(page_100["people"].as_array().unwrap().len(), 100);
    let cursor_101 = page_100["next_cursor"].as_str().unwrap().to_owned();
    let (status, page_last) = get_blocked(
        server.address,
        Some(&token),
        &format!("limit=100&cursor={cursor_101}"),
    )
    .await;
    assert_eq!(status, 200);
    assert_eq!(page_last["people"].as_array().unwrap().len(), 1);
    assert!(page_last.get("next_cursor").is_none());

    for query in ["limit=0", "limit=101", "limit=abc", "limit=-1", "limit="] {
        let (status, body) = get_blocked(server.address, Some(&token), query).await;
        assert_eq!(status, 400, "{query}");
        assert_eq!(body["code"], "invalid_request", "{query}");
    }

    for handle in ["chat_peer_1", "chat_peer_2"] {
        fx.user(handle).await;
        assert_eq!(
            request(
                server.address,
                Some(&other_token),
                "POST",
                "/v1/conversations/direct",
                &format!(r#"{{"handle":"{handle}"}}"#),
            )
            .await
            .0,
            201
        );
    }
    let (status, conv_list) = get(
        server.address,
        Some(&other_token),
        "/v1/conversations?limit=1",
    )
    .await;
    assert_eq!(status, 200);
    let conv_cursor = conv_list["next_cursor"].as_str().unwrap().to_owned();

    let bad_utf8 = URL_SAFE_NO_PAD.encode([0xff, 0xfe]);
    let json_cursor = URL_SAFE_NO_PAD.encode(r#"{"offset":2}"#);
    let bad_time =
        URL_SAFE_NO_PAD.encode("blocked:not_a_number:019b0000-0000-7000-8000-000000000001");
    let bad_uuid = URL_SAFE_NO_PAD.encode("blocked:0:not-a-uuid");
    let pre_epoch_year = URL_SAFE_NO_PAD
        .encode("blocked:-377705116800000000000:019b0000-0000-7000-8000-000000000001");
    let pre_epoch_one = URL_SAFE_NO_PAD.encode("blocked:-1:019b0000-0000-7000-8000-000000000001");
    let too_long_raw = "a".repeat(129);
    let too_long_b64 = URL_SAFE_NO_PAD.encode(format!("blocked:0:{}", "x".repeat(90)));
    assert!(too_long_b64.len() > 128);

    for bad_cursor in [
        "bad",
        "",
        "abc=",
        &bad_utf8,
        &json_cursor,
        &bad_time,
        &bad_uuid,
        &pre_epoch_year,
        &pre_epoch_one,
        &too_long_raw,
        &too_long_b64,
        &conv_cursor,
    ] {
        let (status, body) = get_blocked(
            server.address,
            Some(&token),
            &format!("cursor={bad_cursor}"),
        )
        .await;
        assert_eq!(status, 400, "cursor={bad_cursor}");
        assert_eq!(body["code"], "invalid_request", "cursor={bad_cursor}");
        if !bad_cursor.is_empty() {
            assert!(!body.to_string().contains(bad_cursor));
        }
    }

    // Switch off (`RELAY_CONTACT_STOPS = false`): PUT returns 404, GET /v1/contacts/blocked still works identically.
    assert_eq!(
        block(disabled_server.address, &other_token, caller).await,
        404
    );
    let (status, disabled_page) =
        get_blocked(disabled_server.address, Some(&token), "limit=100").await;
    assert_eq!(status, 200);
    assert_eq!(disabled_page, page_100);
    assert_eq!(
        get_blocked(disabled_server.address, Some(&token), "limit=0")
            .await
            .0,
        400
    );

    for tok in [None, Some("invalid")] {
        let (status, body) = get_blocked(server.address, tok, "").await;
        assert_eq!(status, 401);
        assert_eq!(body["code"], "unauthorized");
    }

    sqlx::query("UPDATE devices SET revoked_at = now() WHERE id = $1")
        .bind(device.0)
        .execute(&fx.pool)
        .await
        .unwrap();
    let (status, body) = get_blocked(server.address, Some(&token), "").await;
    assert_eq!(status, 401);
    assert_eq!(body["code"], "unauthorized");

    sqlx::query("UPDATE devices SET revoked_at = NULL WHERE id = $1")
        .bind(device.0)
        .execute(&fx.pool)
        .await
        .unwrap();
    common::delete_user(&fx.pool, caller).await.unwrap();
    let (status, body) = get_blocked(server.address, Some(&token), "").await;
    assert_eq!(status, 401);
    assert_eq!(body["code"], "unauthorized");

    disabled_server.stop().await;
    server.stop().await;
    fx.pool.close().await;
}
