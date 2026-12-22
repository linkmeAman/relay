# Push spike — Agent results (`REL-011`, `DEC-018`, `WF-004`)

> Copied from origin/spike/push@566ca8e (throwaway branch, WF-004). Historical spike record; not updated since.
>
> Spike code paths and commands below are on origin/spike/push; they are absent from main.

- **Branch:** `spike/push` (throwaway spike branch; never merged per `WF-004`)
- **Plan:** [push-spike.md](../push-spike.md)
- **Owner runbook:** [push-owner-steps.md](push-owner-steps.md)
- **Date:** 2026-12-07
- **Time box / spent:** 6 hours max (`docs/spikes/push-spike.md:46`) / ~0.8 hours spent by agent
- **Overall Result:** **PARTIAL (agent-runnable scope PASS; physical Android/iOS device delivery PENDING owner steps)**

## 1. Goal and exit criteria (`DEC-018`)

- **Goal (`prj-docs/01_project_plan.md:94-100`):** Register an FCM token and an APNs token with a throwaway test server and deliver one notification to a real device. Generic push content only — never message text in payloads (`ADR-011`, `ADR-013`).
- **Exit criteria (`REL-011`, `docs/governance/12_release_gates.md:105`):**
  1. FCM token registered with test server; delivery to a real Android device.
  2. APNs token registered with test server; delivery to a real iOS device.
  3. Written spike notes linked in `docs/gates/G1.md`.

## 2. Hypotheses tested

1. **H1 (APNs `.p8` JWT + HTTP/2):** A PKCS#8 P-256 `.p8` key can mint a valid ES256 provider JWT (`kid`, `iss`, `iat`) and send a generic alert over HTTP/2 to `/3/device/<token>`.
   - **Proven locally:** Cryptographic ES256 JWT generation/verification and `h2c` HTTP/2 dispatch to a mock APNs endpoint (`spikes/push/sender/tests/push_integration.rs`). Live TLS handshake & delivery to `api.sandbox.push.apple.com` awaits owner `.p8` + physical iOS device.
2. **H2 (FCM HTTP v1 + Android Flutter app):** A GCP/Firebase service-account JSON can mint an RS256 OAuth2 assertion (`firebase.messaging` scope), exchange it for a bearer token, and dispatch a generic notification to `/v1/projects/{project_id}/messages:send`; the Flutter app compiles cleanly with `firebase_core` + `firebase_messaging`.
   - **Proven locally:** Cryptographic RS256 JWT generation/verification, mock OAuth2 + FCM HTTP v1 dispatch, and `flutter analyze` / `flutter test` with `firebase_core 5.2.0` + `firebase_messaging 17.1.0`. Live delivery awaits owner `google-services.json`, service-account JSON, and physical Android device.
3. **H3 (Throwaway server + privacy invariants):** An Axum server (`POST /register`, `POST /send`) can coordinate both platforms while keeping payloads generic (`ADR-011`, `ADR-013`) and keeping tokens/keys out of logs (`SEC-001`).
   - **Proven locally:** End-to-end integration test exercises `/register` + `/send` for both `android` and `ios`, validates `assert_generic_payload`, and captures `tracing` logs to prove zero raw push tokens, OAuth bearer tokens, or private keys appear in logs.

## 3. Artifacts built

| Artifact | Purpose | Governing rules |
|---|---|---|
| `spikes/push/sender` (on `origin/spike/push`) | Standalone Rust crate (`[workspace]` isolated from root) providing CLI (`send-fcm`, `send-apns`) and throwaway server (`serve`: `GET /healthz`, `POST /register`, `POST /send`) | `WF-004`, `SEC-001`, `ADR-011`, `ADR-013` |
| `spikes/push/app` (on `origin/spike/push`) | Flutter app (`relay_push_spike`) registering FCM on Android (`firebase_core` + `firebase_messaging` `register()`/`onRegistered`) and APNs on iOS (`MethodChannel('relay.spike/push')` in `AppDelegate.swift`), printing/displaying the token and posting to `POST /register` | `WF-004`, `REL-011` |
| `spikes/push/.gitignore` (on `origin/spike/push`) | Prevents committing `.p8`, `google-services.json`, `GoogleService-Info.plist`, `*service-account*.json`, or `target/` | `SEC-001` |
| `.github/workflows/spike-push.yml` (on `origin/spike/push`) | Spike-only CI workflow running `cargo fmt/clippy/test` in `spikes/push/sender` and `flutter analyze/test` in `spikes/push/app` | `WF-004` |

## 4. Crates and Flutter packages added (spike-only)

### Rust crates (`spikes/push/sender/Cargo.toml`)
Kept out of the root `Cargo.toml` workspace so `gate-g2.sh` and `deny.toml` remain unaffected:
- `anyhow 1.0.105` — CLI error context
- `aws-lc-rs 1.18.1` — ES256 (`.p8` APNs), RS256 (Google OAuth2), and SHA-256 log-redaction fingerprints (`SEC-001`)
- `axum 0.8.9` — throwaway `POST /register` and `POST /send` HTTP server
- `base64 0.23.1` — base64url JWT encoding
- `clap 4.6.7` — CLI flags and env var binding (`FCM_SERVICE_ACCOUNT_JSON`, `APNS_*`)
- `reqwest 0.13.5` (`rustls`, `http2`, `json`, `form`) — TLS via `rustls` + HTTP/2 client for APNs and FCM HTTP v1
- `rustls-pki-types 1.16.0` — PKCS#8 PEM parsing for `.p8` and service-account private keys
- `serde 1.0.229`, `serde_json 1.0.157` — JSON payloads and credentials parsing
- `thiserror 2.0.21` — typed module errors
- `time 0.3.55` — UNIX epoch `iat`/`exp` timestamps
- `tokio 1.54.1` — async runtime
- `tracing 0.1.44`, `tracing-subscriber 0.3.23` — structured logging (tested for `SEC-001` redaction)

### Flutter / Android packages (`spikes/push/app/pubspec.yaml`, `pubspec.lock`, `android/settings.gradle.kts`)
- `firebase_core 5.2.0` — Firebase initialization on Android
- `firebase_messaging 17.1.0` — FCM permission + token registration (`register()` / `onRegistered`) and foreground message stream
- `material_ui 1.12.0` — UI widgets (default template dependency in Flutter 3.50.2)
- `flutter_lints 6.0.0` (dev) — Dart lints
- `com.google.gms.google-services 4.6.0` (Android Gradle plugin, conditionally applied in `android/app/build.gradle.kts` when `google-services.json` exists)

## 5. Commands run and real output

### Toolchain inspection
```text
rustc 1.100.1 (20ddd0171 2026-11-25)
cargo 1.100.1 (3acc79c0c 2026-11-05)
Flutter 3.50.2 • channel stable • https://github.com/flutter/flutter.git
Dart SDK version: 3.14.2 (stable) (Tue Dec 1 00:07:37 2026 -0800) on "macos_arm64"
```
`flutter --suppress-analytics doctor -v`:
```text
[✓] Flutter (Channel stable, 3.50.2, on macOS 27.2.1 26B131 darwin-arm64, locale en-IN)
[!] Android toolchain - develop for Android devices (Android SDK version 37.0.0)
    ✗ cmdline-tools component is missing.
    ✗ Android license status unknown.
[!] Xcode - develop for iOS and macOS
    ✗ Xcode installation is incomplete; a full installation is necessary for iOS and macOS development.
    ! CocoaPods not installed.
```
`which adb` → `adb not found`; `pod` → `pod not found`.

### Rust sender checks (`spikes/push/sender`)
Command:
```sh
cd spikes/push/sender && cargo fmt --check && cargo clippy --offline --all-targets -- -D warnings && cargo test --offline
```
Output:
```text
    Checking relay-push-spike-sender v0.1.0 (<workspace>/spikes/push/sender)
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 7.57s
   Compiling relay-push-spike-sender v0.1.0 (<workspace>/spikes/push/sender)
    Finished `test` profile [unoptimized + debuginfo] target(s) in 5.88s
     Running unittests src/lib.rs (...)
running 3 tests
test redact::tests::redacts_secret_in_debug_and_display ... ok
test payload::tests::rejects_non_generic_body_or_message_fields ... ok
test payload::tests::fcm_and_apns_payloads_pass_generic_check ... ok
test result: ok. 3 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s

     Running unittests src/main.rs (...)
running 0 tests
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s

     Running tests/push_integration.rs (...)
running 3 tests
test apns_es256_jwt_verifies_with_public_key ... ok
test google_oauth_rs256_jwt_verifies_with_public_key ... ok
test end_to_end_server_register_send_and_sec001_redaction ... ok
test result: ok. 3 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.66s
```

### Flutter app checks (`spikes/push/app`)
Command:
```sh
cd spikes/push/app && flutter --suppress-analytics analyze && flutter --suppress-analytics test
```
Output:
```text
Analyzing app...
No issues found! (ran in 22.5s)
00:00 +0: loading <workspace>/spikes/push/app/test/widget_test.dart
00:00 +0: registers device push token and posts to throwaway server
00:00 +1: displays error when push registration fails
00:00 +2: All tests passed!
```

## 6. `verify` markers resolution

| Marker in `docs/spikes/push-spike.md` | Status | Verified detail |
|---|---|---|
| APNs key format & headers/endpoint | **Resolved** (Apple developer docs) | PKCS#8 EC P-256 `.p8` PEM; ES256 JWT (`alg: ES256`, `kid`, `iss`, `iat`); HTTP/2 `POST https://api.sandbox.push.apple.com/3/device/<device_token>` (or `api.push.apple.com`), headers `authorization: bearer <jwt>`, `apns-topic: <bundle_id>`, `apns-push-type: alert`, `apns-priority: 10`. |
| FCM API endpoint/version & OAuth2 scope | **Resolved** (Firebase docs) | `POST https://fcm.googleapis.com/v1/projects/{project_id}/messages:send`; RS256 JWT assertion exchanged at `https://oauth2.googleapis.com/token` with scope `https://www.googleapis.com/auth/firebase.messaging`. |
| Server framework | **Resolved** | `axum 0.8.9` + `reqwest 0.13.5` (`rustls`, `http2`) + `aws-lc-rs 1.18.1`. |
| `firebase_core` / `firebase_messaging` versions & Android plugin | **Resolved** | `firebase_core 5.2.0`, `firebase_messaging 17.1.0` (`register()` / `onRegistered`, replacing deprecated `getToken()`), `com.google.gms.google-services 4.6.0`. |
| Local machine toolchains | **Resolved** | `rustc 1.100.1`, `cargo 1.100.1`, `Flutter 3.50.2`, `Dart 3.14.2`, Android SDK `37.0.0` (no `cmdline-tools` / `adb`), incomplete Xcode, no CocoaPods. |
| Apple Developer Portal exact steps / provisioning profile flow | `verify` (owner-only) | Requires owner Apple Developer account and Xcode Signing & Capabilities. |
| Firebase Console exact UI click-path | `verify` (owner-only) | Requires owner Google/Firebase project. |
| Simulator/emulator vs physical device token behavior | `verify` (owner-only) | iOS simulators generally cannot receive remote APNs device tokens; run on physical Android and iOS devices per `REL-011`. |

## 7. Risks and fallbacks

- **APNs provisioning / account delay:** Use APNs sandbox (`APNS_SANDBOX=true`, `api.sandbox.push.apple.com`) first; `G1` stays blocked on `REL-011` until a real device receives one push.
- **Credential leak (`SEC-001`):** `.p8`, `google-services.json`, and service-account JSON are gitignored in `spikes/push/.gitignore` and supplied only via env vars/local paths outside git.
- **Time-box overrun:** Stop at 6h total and escalate via `DEC-020` if push delivery is blocked by account/store issues.
