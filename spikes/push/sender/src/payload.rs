//! Generic push payload constructors and content-safety checks (ADR-011, ADR-013, SEC-001).

use serde::Serialize;
use thiserror::Error;

/// Default generic push title (contains zero user or message data).
pub const GENERIC_TITLE: &str = "Relay";
/// Default generic push body (contains zero user or message data).
pub const GENERIC_BODY: &str = "You have new activity";
/// Generic sync hint key/value so the app triggers a sync on wake.
pub const GENERIC_HINT_KEY: &str = "relay_hint";
/// Generic sync hint value.
pub const GENERIC_HINT_VALUE: &str = "sync";

/// Errors when validating a push payload against privacy rules.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum PayloadError {
    /// A payload attempted to carry forbidden message or sender content.
    #[error("push payload must not contain message content or disallowed field: {0}")]
    DisallowedContent(&'static str),
}

/// FCM HTTP v1 request envelope: `POST /v1/projects/{project_id}/messages:send`.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct FcmSendRequest<'a> {
    /// FCM v1 message object.
    pub message: FcmMessage<'a>,
}

/// Inner FCM HTTP v1 message.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct FcmMessage<'a> {
    /// Target device registration token.
    pub token: &'a str,
    /// Generic visible notification.
    pub notification: GenericAlert<'a>,
    /// Generic wake-up hint.
    pub data: FcmData<'a>,
}

/// Generic visible notification alert shared across FCM and APNs.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct GenericAlert<'a> {
    /// Static generic title.
    pub title: &'a str,
    /// Static generic body.
    pub body: &'a str,
}

/// Generic FCM data map (strings only per FCM HTTP v1 spec).
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct FcmData<'a> {
    /// Always `"sync"`.
    pub relay_hint: &'a str,
}

/// APNs HTTP/2 JSON payload: `POST /3/device/{device_token}`.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct ApnsPayload<'a> {
    /// Standard Apple `aps` dictionary.
    pub aps: ApnsAps<'a>,
    /// Generic wake-up hint.
    pub relay_hint: &'a str,
}

/// APNs `aps` dictionary.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct ApnsAps<'a> {
    /// Generic visible alert.
    pub alert: GenericAlert<'a>,
    /// Default notification sound.
    pub sound: &'a str,
}

/// Builds a generic FCM HTTP v1 payload with zero message text (`ADR-011`, `ADR-013`).
pub fn build_fcm_payload(token: &str) -> FcmSendRequest<'_> {
    FcmSendRequest {
        message: FcmMessage {
            token,
            notification: GenericAlert {
                title: GENERIC_TITLE,
                body: GENERIC_BODY,
            },
            data: FcmData {
                relay_hint: GENERIC_HINT_VALUE,
            },
        },
    }
}

/// Builds a generic APNs payload with zero message text (`ADR-011`, `ADR-013`).
pub fn build_apns_payload() -> ApnsPayload<'static> {
    ApnsPayload {
        aps: ApnsAps {
            alert: GenericAlert {
                title: GENERIC_TITLE,
                body: GENERIC_BODY,
            },
            sound: "default",
        },
        relay_hint: GENERIC_HINT_VALUE,
    }
}

/// Verifies a serialized push JSON payload contains no message bodies or disallowed keys.
///
/// Used both at outbound dispatch time and in tests (`push-spike.md` step 5).
pub fn assert_generic_payload(json: &serde_json::Value) -> Result<(), PayloadError> {
    const FORBIDDEN_KEYS: &[&str] = &[
        "message_body",
        "message_text",
        "text",
        "sender_name",
        "sender_handle",
        "preview",
        "snippet",
    ];

    fn check_value(
        value: &serde_json::Value,
        forbidden: &[&'static str],
    ) -> Result<(), PayloadError> {
        match value {
            serde_json::Value::Object(map) => {
                for (key, nested) in map {
                    let lower = key.to_ascii_lowercase();
                    for &bad in forbidden {
                        if lower == bad {
                            return Err(PayloadError::DisallowedContent(bad));
                        }
                    }
                    if lower == "body" && nested.as_str() != Some(GENERIC_BODY) {
                        return Err(PayloadError::DisallowedContent("non-generic body"));
                    }
                    if lower == "title" && nested.as_str() != Some(GENERIC_TITLE) {
                        return Err(PayloadError::DisallowedContent("non-generic title"));
                    }
                    check_value(nested, forbidden)?;
                }
            }
            serde_json::Value::Array(items) => {
                for item in items {
                    check_value(item, forbidden)?;
                }
            }
            _ => {}
        }
        Ok(())
    }

    check_value(json, FORBIDDEN_KEYS)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn fcm_and_apns_payloads_pass_generic_check() -> Result<(), Box<dyn std::error::Error>> {
        let fcm = serde_json::to_value(build_fcm_payload("tok"))?;
        let apns = serde_json::to_value(build_apns_payload())?;
        assert_generic_payload(&fcm)?;
        assert_generic_payload(&apns)?;
        Ok(())
    }

    #[test]
    fn rejects_non_generic_body_or_message_fields() {
        let leaked_body = json!({
            "aps": { "alert": { "title": GENERIC_TITLE, "body": "Hello Alice!" } }
        });
        assert_eq!(
            assert_generic_payload(&leaked_body),
            Err(PayloadError::DisallowedContent("non-generic body"))
        );

        let leaked_field = json!({
            "message": { "data": { "sender_handle": "alice" } }
        });
        assert_eq!(
            assert_generic_payload(&leaked_field),
            Err(PayloadError::DisallowedContent("sender_handle"))
        );
    }
}
