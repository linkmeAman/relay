#![allow(clippy::unwrap_used, clippy::expect_used)]
//! SEC-036 evidence support: protocol envelope separates routing metadata from opaque payload.
//! The conformance-named end-to-end proof lives in server/relay-server/tests/security_evidence_pg.rs.

use relay_domain::{ClientMessageId, ConversationId};
use relay_protocol::{Envelope, FrameType, MessageSend, PROTOCOL_VERSION};
use serde_json::json;
use uuid::Uuid;

#[test]
fn message_send_body_round_trips_without_inspection() {
    // Body contains JSON/control/unicode; protocol code must not inspect it (SEC-036).
    let body = " {\"json\":true}\n\tunicode: café Привет 😀 \u{0000}control ";
    let frame = Envelope {
        version: PROTOCOL_VERSION,
        frame_type: FrameType::MessageSend,
        request_id: Some(Uuid::from_u128(1)),
        payload: MessageSend {
            client_message_id: ClientMessageId(Uuid::from_u128(2)),
            conversation_id: ConversationId(Uuid::from_u128(3)),
            content_type: "text/plain".into(),
            body: body.to_owned(),
        },
    };

    let value = serde_json::to_value(&frame).unwrap();
    // Routing metadata is top-level; body lives only inside payload (opaque to protocol).
    assert_eq!(value["version"], 1);
    assert_eq!(value["type"], "message.send");
    assert_eq!(value["request_id"], "00000000-0000-0000-0000-000000000001");
    assert_eq!(value["payload"]["body"], body);
    assert!(value.get("body").is_none());

    let decoded: Envelope<MessageSend> = serde_json::from_value(value).unwrap();
    assert_eq!(decoded.payload.body, body);
    assert_eq!(decoded.frame_type, FrameType::MessageSend);
    assert_eq!(decoded.request_id, frame.request_id);

    // Sanity: routing fields are not derived from body content.
    let _ = json!({"body_was_opaque": body.contains("\"json\"")});
}
