#![allow(clippy::unwrap_used, clippy::expect_used)]

mod support;

use relay_domain::{ConversationId, SequenceNumber};
use relay_network::{ApiClient, Error};
use relay_protocol::http::*;
use serde_json::{Value, json};
use support::{Exchange, server};

const DIRECT_RES: &str =
    include_str!("../../../docs/protocol/fixtures/http/direct_conversation_response.json");
const SINGLE_RES: &str =
    include_str!("../../../docs/protocol/fixtures/http/conversation_single_response.json");
const LIST_RES: &str =
    include_str!("../../../docs/protocol/fixtures/http/conversation_list_response.json");
const MESSAGES_RES: &str =
    include_str!("../../../docs/protocol/fixtures/http/conversation_messages_response.json");
const CONV_ID: &str = "019b0000-0000-7000-8000-000000000100";

fn exchange(
    method: &'static str,
    path: &str,
    body: Value,
    access: Option<&'static str>,
    status: u16,
    response: &str,
) -> Exchange {
    Exchange {
        method,
        path: path.into(),
        body,
        access,
        status,
        response: response.into(),
    }
}

#[tokio::test]
async fn open_direct_handles_201_created_and_200_existing() {
    let expected: DirectConversationResponse = serde_json::from_str(DIRECT_RES).unwrap();
    let (url, thread) = server(vec![
        exchange(
            "POST",
            "/v1/conversations/direct",
            json!({ "handle": "bob_1" }),
            Some("secret-access"),
            201,
            DIRECT_RES,
        ),
        exchange(
            "POST",
            "/v1/conversations/direct",
            json!({ "handle": "bob_1" }),
            Some("secret-access"),
            200,
            DIRECT_RES,
        ),
    ]);
    let api = ApiClient::new(url).unwrap();

    let (summary, created) = api.open_direct("secret-access", "bob_1").await.unwrap();
    assert!(created);
    assert_eq!(summary, expected.conversation);

    let (summary, created) = api.open_direct("secret-access", "bob_1").await.unwrap();
    assert!(!created);
    assert_eq!(summary, expected.conversation);

    thread.join().unwrap();
}

#[tokio::test]
async fn list_conversations_serializes_only_some_query_fields_without_client_bounds_check() {
    let expected_first: ConversationListResponse = serde_json::from_str(LIST_RES).unwrap();
    let paged_res = json!({
        "conversations": expected_first.conversations,
        "next_cursor": "next-page-token"
    })
    .to_string();

    let (url, thread) = server(vec![
        exchange(
            "GET",
            "/v1/conversations",
            Value::Null,
            Some("test-access"),
            200,
            LIST_RES,
        ),
        exchange(
            "GET",
            "/v1/conversations?limit=20",
            Value::Null,
            Some("test-access"),
            200,
            LIST_RES,
        ),
        exchange(
            "GET",
            "/v1/conversations?cursor=a%2Bb%3Dc%26d",
            Value::Null,
            Some("test-access"),
            200,
            &paged_res,
        ),
        exchange(
            "GET",
            "/v1/conversations?limit=150&cursor=cur_1",
            Value::Null,
            Some("test-access"),
            200,
            LIST_RES,
        ),
    ]);
    let api = ApiClient::new(url).unwrap();

    let res = api
        .list_conversations("test-access", &ConversationListQuery::default())
        .await
        .unwrap();
    assert_eq!(res, expected_first);

    let res = api
        .list_conversations(
            "test-access",
            &ConversationListQuery {
                limit: Some(20),
                cursor: None,
            },
        )
        .await
        .unwrap();
    assert_eq!(res, expected_first);

    let res = api
        .list_conversations(
            "test-access",
            &ConversationListQuery {
                limit: None,
                cursor: Some("a+b=c&d".into()),
            },
        )
        .await
        .unwrap();
    assert_eq!(res.next_cursor.as_deref(), Some("next-page-token"));

    let res = api
        .list_conversations(
            "test-access",
            &ConversationListQuery {
                limit: Some(150),
                cursor: Some("cur_1".into()),
            },
        )
        .await
        .unwrap();
    assert_eq!(res, expected_first);

    thread.join().unwrap();
}

#[tokio::test]
async fn conversation_gets_one_summary_and_preserves_contact_state() {
    let conv_id: ConversationId = CONV_ID.parse().unwrap();
    let expected: DirectConversationResponse = serde_json::from_str(SINGLE_RES).unwrap();
    assert!(expected.conversation.contact_state.is_some());

    let (url, thread) = server(vec![exchange(
        "GET",
        &format!("/v1/conversations/{CONV_ID}"),
        Value::Null,
        Some("secret-access"),
        200,
        SINGLE_RES,
    )]);
    let api = ApiClient::new(url).unwrap();

    let res = api.conversation("secret-access", conv_id).await.unwrap();
    assert_eq!(res, expected.conversation);
    assert!(res.contact_state.unwrap().blocked_by_me);

    thread.join().unwrap();
}

#[tokio::test]
async fn conversation_decodes_older_server_without_contact_state() {
    let conv_id: ConversationId = CONV_ID.parse().unwrap();
    let (url, thread) = server(vec![exchange(
        "GET",
        &format!("/v1/conversations/{CONV_ID}"),
        Value::Null,
        Some("secret-access"),
        200,
        DIRECT_RES,
    )]);
    let api = ApiClient::new(url).unwrap();

    let res = api.conversation("secret-access", conv_id).await.unwrap();
    assert_eq!(res.contact_state, None);

    thread.join().unwrap();
}

#[tokio::test]
async fn history_encodes_query_and_decodes_parked_message_without_body() {
    let conv_id: ConversationId = CONV_ID.parse().unwrap();
    let expected_first: ConversationMessagesResponse = serde_json::from_str(MESSAGES_RES).unwrap();
    let parked_page = json!({
        "messages": [
            {
                "id": "019b0000-0000-7000-8000-000000000201",
                "sequence_number": 40,
                "sender_id": "019b0000-0000-7000-8000-000000000010",
                "sender_device_id": "019b0000-0000-7000-8000-000000000020",
                "client_message_id": "019b0000-0000-7000-8000-000000000031",
                "content_type": "text/plain",
                "created_at": "2026-12-08T12:00:01Z",
                "parked": true
            }
        ],
        "next_before": null
    })
    .to_string();

    let (url, thread) = server(vec![
        exchange(
            "GET",
            &format!("/v1/conversations/{CONV_ID}/messages"),
            Value::Null,
            Some("test-access"),
            200,
            MESSAGES_RES,
        ),
        exchange(
            "GET",
            &format!("/v1/conversations/{CONV_ID}/messages?before=42"),
            Value::Null,
            Some("test-access"),
            200,
            &parked_page,
        ),
        exchange(
            "GET",
            &format!("/v1/conversations/{CONV_ID}/messages?limit=25"),
            Value::Null,
            Some("test-access"),
            200,
            MESSAGES_RES,
        ),
        exchange(
            "GET",
            &format!("/v1/conversations/{CONV_ID}/messages?before=0&limit=200"),
            Value::Null,
            Some("test-access"),
            200,
            &parked_page,
        ),
    ]);
    let api = ApiClient::new(url).unwrap();

    let res = api
        .history("test-access", conv_id, &HistoryQuery::default())
        .await
        .unwrap();
    assert_eq!(res, expected_first);

    let res = api
        .history(
            "test-access",
            conv_id,
            &HistoryQuery {
                before: Some(SequenceNumber(42)),
                limit: None,
            },
        )
        .await
        .unwrap();
    assert_eq!(res.messages.len(), 1);
    assert!(res.messages[0].parked);
    assert_eq!(res.messages[0].body, None);
    assert_eq!(res.next_before, None);

    let res = api
        .history(
            "test-access",
            conv_id,
            &HistoryQuery {
                before: None,
                limit: Some(25),
            },
        )
        .await
        .unwrap();
    assert_eq!(res, expected_first);

    let res = api
        .history(
            "test-access",
            conv_id,
            &HistoryQuery {
                before: Some(SequenceNumber(0)),
                limit: Some(200),
            },
        )
        .await
        .unwrap();
    assert!(res.messages[0].parked);
    assert_eq!(res.messages[0].body, None);

    thread.join().unwrap();
}

#[tokio::test]
async fn chat_endpoints_map_http_errors_and_redact_bodies() {
    let conv_id: ConversationId = CONV_ID.parse().unwrap();
    let (url, thread) = server(vec![
        exchange(
            "POST",
            "/v1/conversations/direct",
            json!({ "handle": "unknown_user" }),
            Some("secret-access"),
            404,
            r#"{"code":"not_found","message":"secret-server-detail"}"#,
        ),
        exchange(
            "GET",
            "/v1/conversations?limit=0",
            Value::Null,
            Some("secret-access"),
            400,
            r#"{"code":"invalid_request","message":"secret-server-detail"}"#,
        ),
        exchange(
            "GET",
            &format!("/v1/conversations/{CONV_ID}/messages"),
            Value::Null,
            Some("secret-access"),
            404,
            r#"{"code":"not_found","message":"secret-server-detail"}"#,
        ),
        exchange(
            "GET",
            &format!("/v1/conversations/{CONV_ID}/messages"),
            Value::Null,
            Some("secret-access"),
            401,
            r#"{"code":"unauthorized","message":"secret-server-detail"}"#,
        ),
        exchange(
            "GET",
            &format!("/v1/conversations/{CONV_ID}"),
            Value::Null,
            Some("secret-access"),
            404,
            r#"{"code":"not_found","message":"secret-server-detail"}"#,
        ),
        exchange(
            "GET",
            &format!("/v1/conversations/{CONV_ID}"),
            Value::Null,
            Some("secret-access"),
            401,
            r#"{"code":"unauthorized","message":"secret-server-detail"}"#,
        ),
        exchange(
            "GET",
            &format!("/v1/conversations/{CONV_ID}"),
            Value::Null,
            Some("secret-access"),
            500,
            r#"{"code":"internal","message":"secret-server-detail"}"#,
        ),
    ]);
    let api = ApiClient::new(url.clone()).unwrap();

    let err = api
        .open_direct("secret-access", "unknown_user")
        .await
        .unwrap_err();
    assert!(matches!(
        err,
        Error::Api(e) if e.status == 404 && e.code == HttpErrorCode::NotFound
    ));
    assert!(!format!("{err:?} {err}").contains("secret"));
    assert!(!format!("{err:?} {err}").contains(&url));

    let err = api
        .list_conversations(
            "secret-access",
            &ConversationListQuery {
                limit: Some(0),
                cursor: None,
            },
        )
        .await
        .unwrap_err();
    assert!(matches!(
        err,
        Error::Api(e) if e.status == 400 && e.code == HttpErrorCode::InvalidRequest
    ));
    assert!(!format!("{err:?} {err}").contains("secret"));

    let err = api
        .history("secret-access", conv_id, &HistoryQuery::default())
        .await
        .unwrap_err();
    assert!(matches!(
        err,
        Error::Api(e) if e.status == 404 && e.code == HttpErrorCode::NotFound
    ));
    assert!(!format!("{err:?} {err}").contains("secret"));

    let err = api
        .history("secret-access", conv_id, &HistoryQuery::default())
        .await
        .unwrap_err();
    assert!(matches!(
        err,
        Error::Api(e) if e.status == 401 && e.code == HttpErrorCode::Unauthorized
    ));
    assert!(!format!("{err:?} {err}").contains("secret"));

    let err = api
        .conversation("secret-access", conv_id)
        .await
        .unwrap_err();
    assert!(matches!(
        err,
        Error::Api(e) if e.status == 404 && e.code == HttpErrorCode::NotFound
    ));
    let text = format!("{err:?} {err}");
    assert!(!text.contains("secret"));
    assert!(!text.contains(CONV_ID));

    let err = api
        .conversation("secret-access", conv_id)
        .await
        .unwrap_err();
    assert!(matches!(
        err,
        Error::Api(e) if e.status == 401 && e.code == HttpErrorCode::Unauthorized
    ));
    let text = format!("{err:?} {err}");
    assert!(!text.contains("secret"));
    assert!(!text.contains(CONV_ID));

    let err = api
        .conversation("secret-access", conv_id)
        .await
        .unwrap_err();
    assert!(matches!(
        err,
        Error::Api(e) if e.status == 500 && e.code == HttpErrorCode::Internal
    ));
    let text = format!("{err:?} {err}");
    assert!(!text.contains("secret"));
    assert!(!text.contains(CONV_ID));

    thread.join().unwrap();
}
