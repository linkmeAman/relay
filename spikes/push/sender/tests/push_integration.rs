//! Integration tests for `relay-push-spike-sender` covering JWT signing,
//! FCM HTTP v1 dispatch, APNs HTTP/2 dispatch, throwaway server routes,
//! generic payload guarantees, and SEC-001 log redaction.

use aws_lc_rs::{
    encoding::{AsDer, Pkcs8V1Der},
    rsa::KeySize,
    signature::{
        ECDSA_P256_SHA256_FIXED, ECDSA_P256_SHA256_FIXED_SIGNING, EcdsaKeyPair, KeyPair,
        RSA_PKCS1_2048_8192_SHA256, RsaKeyPair, UnparsedPublicKey,
    },
};
use axum::{
    Form, Json, Router,
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    routing::post,
};
use base64::{
    Engine,
    engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD},
};
use relay_push_spike_sender::{
    apns::ApnsClient,
    config::{ApnsConfig, DeviceToken, FcmConfig},
    fcm::{FCM_OAUTH_SCOPE, FcmClient},
    jwt::{sign_apns_jwt, sign_google_oauth_jwt},
    payload::{GENERIC_BODY, GENERIC_TITLE, assert_generic_payload},
    server::{SpikeServerState, router},
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    io::{self, Write},
    path::PathBuf,
    sync::{Arc, Mutex},
};
use tokio::net::TcpListener;
use tracing_subscriber::fmt::MakeWriter;

fn der_to_pkcs8_pem(der: &[u8]) -> String {
    let b64 = STANDARD.encode(der);
    let mut out = String::from("-----BEGIN PRIVATE KEY-----\n");
    for chunk in b64.as_bytes().chunks(64) {
        if let Ok(line) = std::str::from_utf8(chunk) {
            out.push_str(line);
            out.push('\n');
        }
    }
    out.push_str("-----END PRIVATE KEY-----\n");
    out
}

fn generate_ephemeral_ec_p8() -> Result<(String, Vec<u8>), Box<dyn std::error::Error>> {
    let kp = EcdsaKeyPair::generate(&ECDSA_P256_SHA256_FIXED_SIGNING)
        .map_err(|_| "failed to generate ephemeral P-256 key")?;
    let pub_bytes = kp.public_key().as_ref().to_vec();
    let doc = kp
        .to_pkcs8v1()
        .map_err(|_| "failed to export P-256 PKCS#8")?;
    Ok((der_to_pkcs8_pem(doc.as_ref()), pub_bytes))
}

fn generate_ephemeral_rsa_pem() -> Result<(String, Vec<u8>), Box<dyn std::error::Error>> {
    let kp = RsaKeyPair::generate(KeySize::Rsa2048)
        .map_err(|_| "failed to generate ephemeral RSA-2048 key")?;
    let pub_bytes = kp.public_key().as_ref().to_vec();
    let pkcs8: Pkcs8V1Der<'static> = kp.as_der().map_err(|_| "failed to export RSA PKCS#8")?;
    Ok((der_to_pkcs8_pem(pkcs8.as_ref()), pub_bytes))
}

struct TempFile {
    path: PathBuf,
}

impl TempFile {
    fn new(name: &str, contents: &[u8]) -> io::Result<Self> {
        let mut path = std::env::temp_dir();
        let pid = std::process::id();
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        path.push(format!("relay_push_spike_{pid}_{nanos}_{name}"));
        std::fs::write(&path, contents)?;
        Ok(Self { path })
    }
}

impl Drop for TempFile {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

#[derive(Clone, Default)]
struct LogCapture {
    buf: Arc<Mutex<Vec<u8>>>,
}

impl LogCapture {
    fn contents(&self) -> String {
        let guard = self.buf.lock().unwrap_or_else(|e| e.into_inner());
        String::from_utf8_lossy(&guard).into_owned()
    }
}

struct LogWriter(Arc<Mutex<Vec<u8>>>);

impl Write for LogWriter {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let mut guard = self.0.lock().unwrap_or_else(|e| e.into_inner());
        guard.extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl<'a> MakeWriter<'a> for LogCapture {
    type Writer = LogWriter;

    fn make_writer(&'a self) -> Self::Writer {
        LogWriter(Arc::clone(&self.buf))
    }
}

#[test]
fn apns_es256_jwt_verifies_with_public_key() -> Result<(), Box<dyn std::error::Error>> {
    let (pem, pub_bytes) = generate_ephemeral_ec_p8()?;
    let jwt = sign_apns_jwt(pem.as_bytes(), "KEY1234567", "TEAM765432", 1_700_000_000)?;
    let parts: Vec<&str> = jwt.split('.').collect();
    assert_eq!(parts.len(), 3);

    let header: Value = serde_json::from_slice(&URL_SAFE_NO_PAD.decode(parts[0])?)?;
    assert_eq!(header["alg"], "ES256");
    assert_eq!(header["kid"], "KEY1234567");

    let claims: Value = serde_json::from_slice(&URL_SAFE_NO_PAD.decode(parts[1])?)?;
    assert_eq!(claims["iss"], "TEAM765432");
    assert_eq!(claims["iat"], 1_700_000_000);

    let sig = URL_SAFE_NO_PAD.decode(parts[2])?;
    let signing_input = format!("{}.{}", parts[0], parts[1]);
    UnparsedPublicKey::new(&ECDSA_P256_SHA256_FIXED, &pub_bytes)
        .verify(signing_input.as_bytes(), &sig)
        .map_err(|_| "ES256 signature verification failed")?;
    Ok(())
}

#[test]
fn google_oauth_rs256_jwt_verifies_with_public_key() -> Result<(), Box<dyn std::error::Error>> {
    let (pem, pub_bytes) = generate_ephemeral_rsa_pem()?;
    let jwt = sign_google_oauth_jwt(
        pem.as_bytes(),
        "relay-push@example.iam.gserviceaccount.com",
        "https://oauth2.googleapis.com/token",
        FCM_OAUTH_SCOPE,
        1_700_000_000,
        1_700_003_600,
    )?;
    let parts: Vec<&str> = jwt.split('.').collect();
    assert_eq!(parts.len(), 3);

    let header: Value = serde_json::from_slice(&URL_SAFE_NO_PAD.decode(parts[0])?)?;
    assert_eq!(header["alg"], "RS256");
    assert_eq!(header["typ"], "JWT");

    let claims: Value = serde_json::from_slice(&URL_SAFE_NO_PAD.decode(parts[1])?)?;
    assert_eq!(claims["iss"], "relay-push@example.iam.gserviceaccount.com");
    assert_eq!(claims["scope"], FCM_OAUTH_SCOPE);
    assert_eq!(claims["aud"], "https://oauth2.googleapis.com/token");
    assert_eq!(claims["iat"], 1_700_000_000);
    assert_eq!(claims["exp"], 1_700_003_600);

    let sig = URL_SAFE_NO_PAD.decode(parts[2])?;
    let signing_input = format!("{}.{}", parts[0], parts[1]);
    UnparsedPublicKey::new(&RSA_PKCS1_2048_8192_SHA256, &pub_bytes)
        .verify(signing_input.as_bytes(), &sig)
        .map_err(|_| "RS256 signature verification failed")?;
    Ok(())
}

#[derive(Clone)]
struct RecordedApnsRequest {
    device_token: String,
    authorization: Option<String>,
    topic: Option<String>,
    push_type: Option<String>,
    body: Value,
}

#[derive(Clone, Default)]
struct MockProviderState {
    oauth_assertions: Arc<Mutex<Vec<String>>>,
    fcm_requests: Arc<Mutex<Vec<(String, Value)>>>,
    apns_requests: Arc<Mutex<Vec<RecordedApnsRequest>>>,
}

#[derive(Deserialize)]
struct OAuthForm {
    grant_type: String,
    assertion: String,
}

async fn mock_oauth_token(
    State(state): State<MockProviderState>,
    Form(form): Form<OAuthForm>,
) -> Result<Json<Value>, StatusCode> {
    if form.grant_type != "urn:ietf:params:oauth:grant-type:jwt-bearer" {
        return Err(StatusCode::BAD_REQUEST);
    }
    if let Ok(mut guard) = state.oauth_assertions.lock() {
        guard.push(form.assertion);
    }
    Ok(Json(json!({
        "access_token": "mock-oauth-bearer-secret-999",
        "token_type": "Bearer",
        "expires_in": 3600
    })))
}

async fn mock_fcm_send(
    State(state): State<MockProviderState>,
    Path(project_id): Path<String>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Result<Json<Value>, StatusCode> {
    let auth = headers
        .get("authorization")
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default();
    if auth != "Bearer mock-oauth-bearer-secret-999" {
        return Err(StatusCode::UNAUTHORIZED);
    }
    if let Ok(mut guard) = state.fcm_requests.lock() {
        guard.push((project_id.clone(), body));
    }
    Ok(Json(json!({
        "name": format!("projects/{project_id}/messages/mock-msg-001")
    })))
}

async fn mock_apns_send(
    State(state): State<MockProviderState>,
    Path(device_token): Path<String>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> (StatusCode, HeaderMap) {
    let auth = headers
        .get("authorization")
        .and_then(|v| v.to_str().ok())
        .map(ToOwned::to_owned);
    let topic = headers
        .get("apns-topic")
        .and_then(|v| v.to_str().ok())
        .map(ToOwned::to_owned);
    let push_type = headers
        .get("apns-push-type")
        .and_then(|v| v.to_str().ok())
        .map(ToOwned::to_owned);

    if let Ok(mut guard) = state.apns_requests.lock() {
        guard.push(RecordedApnsRequest {
            device_token,
            authorization: auth,
            topic,
            push_type,
            body,
        });
    }

    let mut resp_headers = HeaderMap::new();
    if let Ok(val) = "11111111-2222-3333-4444-555555555555".parse() {
        resp_headers.insert("apns-id", val);
    }
    (StatusCode::OK, resp_headers)
}

#[tokio::test]
async fn end_to_end_server_register_send_and_sec001_redaction()
-> Result<(), Box<dyn std::error::Error>> {
    let capture = LogCapture::default();
    let subscriber = tracing_subscriber::fmt()
        .with_writer(capture.clone())
        .with_ansi(false)
        .finish();
    let _guard = tracing::subscriber::set_default(subscriber);

    let (rsa_pem, _) = generate_ephemeral_rsa_pem()?;
    let (ec_pem, ec_pub) = generate_ephemeral_ec_p8()?;

    let mock_state = MockProviderState::default();
    let mock_fcm_app = Router::new()
        .route("/token", post(mock_oauth_token))
        .route(
            "/v1/projects/{project_id}/messages:send",
            post(mock_fcm_send),
        )
        .with_state(mock_state.clone());

    let fcm_listener = TcpListener::bind("127.0.0.1:0").await?;
    let fcm_addr = fcm_listener.local_addr()?;
    tokio::spawn(async move {
        let _ = axum::serve(fcm_listener, mock_fcm_app).await;
    });

    let mock_apns_app = Router::new()
        .route("/3/device/{device_token}", post(mock_apns_send))
        .with_state(mock_state.clone());
    let apns_listener = TcpListener::bind("127.0.0.1:0").await?;
    let apns_addr = apns_listener.local_addr()?;
    tokio::spawn(async move {
        let _ = axum::serve(apns_listener, mock_apns_app).await;
    });

    let sa_json = json!({
        "project_id": "relay-spike-proj",
        "client_email": "push@relay-spike-proj.iam.gserviceaccount.com",
        "private_key": rsa_pem,
        "token_uri": format!("http://{fcm_addr}/token")
    });
    let sa_file = TempFile::new("sa.json", sa_json.to_string().as_bytes())?;
    let p8_file = TempFile::new("authkey.p8", ec_pem.as_bytes())?;

    let mut fcm_cfg = FcmConfig::new(&sa_file.path);
    fcm_cfg.fcm_base_url = format!("http://{fcm_addr}");
    let fcm_client = FcmClient::new(fcm_cfg)?;

    let apns_cfg = ApnsConfig {
        key_path: p8_file.path.clone(),
        key_id: "ABC123DEF4".to_owned(),
        team_id: "TEAM123456".to_owned(),
        bundle_id: "com.relay.pushspike".to_owned(),
        sandbox: true,
        base_url_override: Some(format!("http://{apns_addr}")),
    };
    let apns_client = ApnsClient::new_with_http2_prior_knowledge(apns_cfg)?;

    let spike_state = SpikeServerState::from_clients(Some(fcm_client), Some(apns_client));
    let spike_listener = TcpListener::bind("127.0.0.1:0").await?;
    let spike_addr = spike_listener.local_addr()?;
    tokio::spawn(async move {
        let _ = axum::serve(spike_listener, router(spike_state)).await;
    });

    let fcm_secret_token = "fcm-device-token-secret-xyz-12345";
    let apns_secret_token = "deadbeefcafebabe00112233445566778899aabbccddeeff0011223344556677";

    let http = reqwest::Client::new();

    // Register Android + iOS tokens
    let reg_android: Value = http
        .post(format!("http://{spike_addr}/register"))
        .json(&json!({ "platform": "android", "token": fcm_secret_token }))
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    assert_eq!(reg_android["status"], "registered");
    assert_eq!(reg_android["platform"], "android");

    let reg_ios: Value = http
        .post(format!("http://{spike_addr}/register"))
        .json(&json!({ "platform": "ios", "token": apns_secret_token }))
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    assert_eq!(reg_ios["status"], "registered");
    assert_eq!(reg_ios["platform"], "ios");

    // Send FCM via registered token
    let send_android: Value = http
        .post(format!("http://{spike_addr}/send"))
        .json(&json!({ "platform": "android" }))
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    assert_eq!(send_android["status"], "sent");
    assert_eq!(send_android["provider_status"], 200);
    assert_eq!(
        send_android["provider_id"],
        "projects/relay-spike-proj/messages/mock-msg-001"
    );

    // Send APNs via registered token
    let send_ios: Value = http
        .post(format!("http://{spike_addr}/send"))
        .json(&json!({ "platform": "ios" }))
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    assert_eq!(send_ios["status"], "sent");
    assert_eq!(send_ios["provider_status"], 200);
    assert_eq!(
        send_ios["provider_id"],
        "11111111-2222-3333-4444-555555555555"
    );

    // Verify FCM payload and generic content invariant (push-spike.md step 5)
    {
        let fcm_reqs = mock_state
            .fcm_requests
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        assert_eq!(fcm_reqs.len(), 1);
        assert_eq!(fcm_reqs[0].0, "relay-spike-proj");
        assert_eq!(fcm_reqs[0].1["message"]["token"], fcm_secret_token);
        assert_eq!(
            fcm_reqs[0].1["message"]["notification"]["title"],
            GENERIC_TITLE
        );
        assert_eq!(
            fcm_reqs[0].1["message"]["notification"]["body"],
            GENERIC_BODY
        );
        assert_generic_payload(&fcm_reqs[0].1)?;
    }

    // Verify APNs HTTP/2 request headers, JWT signature, and generic payload
    {
        let apns_reqs = mock_state
            .apns_requests
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        assert_eq!(apns_reqs.len(), 1);
        let apns_req = &apns_reqs[0];
        assert_eq!(apns_req.device_token, apns_secret_token);
        assert_eq!(apns_req.topic.as_deref(), Some("com.relay.pushspike"));
        assert_eq!(apns_req.push_type.as_deref(), Some("alert"));
        assert_generic_payload(&apns_req.body)?;

        let bearer = apns_req
            .authorization
            .as_deref()
            .and_then(|h| {
                h.strip_prefix("bearer ")
                    .or_else(|| h.strip_prefix("Bearer "))
            })
            .ok_or("missing bearer prefix on APNs authorization header")?;
        let jwt_parts: Vec<&str> = bearer.split('.').collect();
        assert_eq!(jwt_parts.len(), 3);
        let sig = URL_SAFE_NO_PAD.decode(jwt_parts[2])?;
        let signing_input = format!("{}.{}", jwt_parts[0], jwt_parts[1]);
        UnparsedPublicKey::new(&ECDSA_P256_SHA256_FIXED, &ec_pub)
            .verify(signing_input.as_bytes(), &sig)
            .map_err(|_| "APNs bearer JWT failed ES256 verification")?;
    }

    // Verify SEC-001: logs contain NO tokens, NO OAuth bearer token, NO private keys
    let logs = capture.contents();
    assert!(!logs.contains(fcm_secret_token), "FCM token leaked in logs");
    assert!(
        !logs.contains(apns_secret_token),
        "APNs token leaked in logs"
    );
    assert!(
        !logs.contains("mock-oauth-bearer-secret-999"),
        "OAuth token leaked in logs"
    );
    assert!(
        !logs.contains("BEGIN PRIVATE KEY"),
        "private key leaked in logs"
    );
    assert!(logs.contains("token_fp=sha256:"));

    // Verify DeviceToken debug redaction as well
    let dt = DeviceToken::parse(fcm_secret_token).map_err(|e| e.to_owned())?;
    assert!(!format!("{dt:?}").contains(fcm_secret_token));

    // Verify error handling on empty token and unregistered platform
    let empty_resp = http
        .post(format!("http://{spike_addr}/register"))
        .json(&json!({ "platform": "android", "token": "   " }))
        .send()
        .await?;
    assert_eq!(empty_resp.status(), StatusCode::BAD_REQUEST);

    let fresh_state = SpikeServerState::from_clients(None, None);
    let fresh_listener = TcpListener::bind("127.0.0.1:0").await?;
    let fresh_addr = fresh_listener.local_addr()?;
    tokio::spawn(async move {
        let _ = axum::serve(fresh_listener, router(fresh_state)).await;
    });
    let missing_resp = http
        .post(format!("http://{fresh_addr}/send"))
        .json(&json!({ "platform": "ios" }))
        .send()
        .await?;
    assert_eq!(missing_resp.status(), StatusCode::NOT_FOUND);

    // Ensure HashMap unused warning isn't triggered; check OAuth assertions captured
    let assertions = mock_state
        .oauth_assertions
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    assert_eq!(assertions.len(), 1);
    let _unused: HashMap<&str, &str> = HashMap::new();
    Ok(())
}
