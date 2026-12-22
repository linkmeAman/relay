# Push spike — Owner steps (`REL-011`, `SEC-001`)

> Copied from origin/spike/push@566ca8e (throwaway branch, WF-004). Historical spike record; not updated since.
>
> Spike code paths and commands below are on origin/spike/push; they are absent from main.

These steps require physical Android/iOS devices, developer accounts, and platform tooling that were unavailable in the agent environment (`adb` missing, Android `cmdline-tools`/licenses missing, Xcode incomplete, CocoaPods missing).

> **Security (`SEC-001`):** Never commit `.p8` keys, `google-services.json`, `GoogleService-Info.plist`, or GCP service-account JSON files. `spikes/push/.gitignore` ignores them, and `spikes/push/sender` reads paths/IDs only from environment variables or CLI flags.

## Prerequisites on macOS

1. **Android tooling** (needed to build/sideload on a physical Android device):
   - Install Android Studio / SDK `cmdline-tools` and accept licenses:
     ```sh
     flutter doctor --android-licenses
     ```
   - Enable USB debugging on the physical Android device and verify `adb devices` lists it.
2. **iOS tooling** (needed to build/sideload on a physical iOS device):
   - Install full Xcode from the App Store, select it, and run first-launch setup:
     ```sh
     sudo xcode-select --switch /Applications/Xcode.app/Contents/Developer
     sudo xcodebuild -runFirstLaunch
     ```
   - Connect your physical iOS device over USB and trust the Mac.

## Part A — Create credentials (owner accounts)

1. **Firebase (Android FCM):**
   - (`verify` exact Firebase Console UI flow) Create a Firebase project -> add an Android app with package name `com.relay.relay_push_spike` -> download `google-services.json`.
   - Copy `google-services.json` to `spikes/push/app/android/app/google-services.json` (gitignored).
   - In Firebase Project Settings -> Service accounts -> generate a new private key JSON file and save it outside the repo (e.g. `~/.secrets/relay-firebase-sa.json`).
2. **Apple Developer (iOS APNs):**
   - (`verify` exact Apple Developer Portal UI flow) Register an App ID matching the iOS bundle ID you assign in Xcode (default `com.relay.relayPushSpike` or your chosen bundle ID) with **Push Notifications** enabled.
   - Create an APNs Auth Key (`.p8`), note the 10-character **Key ID** and your 10-character **Team ID**, and save the `.p8` file outside the repo (e.g. `~/.secrets/AuthKey_XXXXXXXXXX.p8`).
   - Open `spikes/push/app/ios/Runner.xcworkspace` (or `Runner.xcodeproj`), select your Team under **Signing & Capabilities**, add the **Push Notifications** capability (and confirm `aps-environment` = `development` in `Runner.entitlements`).

## Part B — Run the throwaway Rust server

Start `spikes/push/sender` in one terminal with your local credential paths (export only the variables for the platforms you are testing):

```sh
export FCM_SERVICE_ACCOUNT_JSON="$HOME/.secrets/relay-firebase-sa.json"
export APNS_KEY_PATH="$HOME/.secrets/AuthKey_XXXXXXXXXX.p8"
export APNS_KEY_ID="YOUR_10_CHAR_KEY_ID"
export APNS_TEAM_ID="YOUR_10_CHAR_TEAM_ID"
export APNS_BUNDLE_ID="com.relay.relayPushSpike"
export APNS_SANDBOX=true

cd spikes/push/sender
cargo run -- serve --bind 0.0.0.0:8080
```

Expected output:
```text
INFO relay_push_spike_sender: push spike throwaway server listening bind=0.0.0.0:8080
```

Verify health from another terminal:
```sh
curl -fsS http://127.0.0.1:8080/healthz
```
Expected output:
```text
ok
```

## Part C — Run the Flutter app on physical devices and register tokens

1. Find your Mac's LAN IP (`ipconfig getifaddr en0`) or, for USB-tethered Android, forward port `8080`:
   ```sh
   adb reverse tcp:8080 tcp:8080
   ```
2. Run the app on your connected device:
   ```sh
   cd spikes/push/app
   flutter run -d <DEVICE_ID>
   ```
3. In the app:
   - Tap **Register for Push** and accept the OS notification permission prompt.
   - Confirm the token is printed on screen and in console output (`PUSH_SPIKE_TOKEN platform=<android|ios> token=...`).
   - Enter `http://127.0.0.1:8080` (with `adb reverse`) or `http://<MAC_LAN_IP>:8080` and tap **Register Token with Throwaway Server**.
   - Expected app UI response:
     ```json
     {"status":"registered","platform":"android","token_fingerprint":"sha256:..."}
     ```
     (or `"platform":"ios"`).
   - Expected server log line (token redacted per `SEC-001`):
     ```text
     INFO relay_push_spike_sender::server: registered push token platform="android" token_fp="sha256:..."
     ```

## Part D — Deliver one generic notification per platform

Send via the throwaway server (using the registered token):

```sh
# Android (FCM HTTP v1)
curl -fsS -X POST http://127.0.0.1:8080/send \
  -H 'Content-Type: application/json' \
  -d '{"platform":"android"}'

# iOS (APNs HTTP/2 sandbox)
curl -fsS -X POST http://127.0.0.1:8080/send \
  -H 'Content-Type: application/json' \
  -d '{"platform":"ios"}'
```

Expected response:
```json
{"status":"sent","platform":"android","provider_status":200,"provider_id":"projects/<project_id>/messages/..."}
```
and for iOS:
```json
{"status":"sent","platform":"ios","provider_status":200,"provider_id":"<apns-uuid>"}
```

Or send directly from the CLI without running the server:
```sh
cd spikes/push/sender
cargo run -- send-fcm --token "<FCM_TOKEN>"
cargo run -- send-apns --token "<APNS_HEX_TOKEN>"
```

Expected CLI output:
```text
FCM sent: status=200 message_name=projects/<project_id>/messages/...
APNs sent: status=200 apns_id=<apns-uuid>
```

## Part E — Record Gate G1 evidence (`REL-011`)

Once both physical devices receive the generic `"Relay"` / `"You have new activity"` notification:
1. Record device model, OS version, timestamp, and `provider_id` (not the raw token, per `SEC-001`) in `docs/spikes/notes/push-agent-results.md` (Result -> `PASS`).
2. Link the notes in `docs/gates/G1.md`.
