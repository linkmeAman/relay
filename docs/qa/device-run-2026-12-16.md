# Device run 2026-12-16: F1 replaced connection clears a valid session

## Environment

Server and CLI used debug builds at commit `bdbcea25fac0b6551b27250f21af336a0672a71d`, with a fresh migrated database and test mail service. The Android phone ran Android 17; its installed debug app was version 0.1.0, built earlier, and was not rebuilt for this run. The phone could not be operated, so the journey used two CLI accounts and separate CLI devices where noted.

## Results

| Row | Step | Result |
|---|---|---|
| P0 | Build and install fresh phone app | BLOCKED: B1 |
| P1 | Launch installed phone app | BLOCKED: B2 |
| P2–P8 | Phone signup, sign-in, chat, live receive, restart history, offline catch-up, sign-out | NOT RUN: B2 |
| 1 | Email-code signup, wrong code and resend | PASS; resend inside cooldown returned the generic response |
| 2 | Sign-in, including wrong password | PASS |
| 3 | Lookup and open chat twice | PASS; same chat returned |
| 4a | Live listener and send on the same CLI device | FAIL: F1; first message delivered, then listeners lost sessions |
| 4b | Live exchange using separate CLI devices for sends | PASS |
| 5 | Offline cursor catch-up | PASS; two missed events arrived once in order |
| 6 | Server outage and reconnect | PASS; send while down failed, listeners reconnected |
| 7 | History after server restart | PASS; ordered history and pagination |
| 8 | Sign-out | PASS; current device revoked, other device remained usable |
| 9 | Remote device revocation | PASS; listener received 4002 and cleared its session |

## F1 — replaced socket reported as revoked

At the run commit, a second socket for the same device replaced the first. `server/relay-server/src/transport/ws/registry.rs:69` cancels the same revocation signal used for real revocation, and `server/relay-server/src/transport/ws/connection.rs:124` sends `4002 SessionRevoked`. The old CLI listener treated that as revocation and cleared valid credentials; the device remained active on the server. Overlapping mobile reconnects may be affected, but were not tested on the phone.

This close already conflicts with `PRO-019`, which reserves `4002` for a revoked session or device. [ADR-040](../adr/ADR-040-replaced-connection-close-code.md) proposes a distinct close code; it is **Proposed**, pending owner acceptance, so the server is unchanged.

An interim mitigation that confirmed `4002` with `GET /v1/me` (ADR-031) before clearing credentials was withdrawn from the CLI and the client core: it conflicts with the MUST rules `CE-043` and `PRO-020`, which require a `4002` to clear the local session, stop reconnecting and signal sign-out. It is parked for the owner as ADR-040 option C. Both clients again sign out on every `4002`.

The CLI now avoids F1 by refusing a concurrent connection: `relay listen` holds an exclusive lock in its config directory, and `relay send` on the same config directory fails at once without opening a socket, asking the user to send from a second device profile (another `RELAY_CONFIG_DIR`). Row 4a therefore no longer reproduces as written; the supported flow is row 4b. Overlapping mobile reconnects are not covered by this guard and remain unverified. None of these changes were part of the original run; see the integrated-branch rerun below.

## Blocks and verdict

- **B1:** The fresh Android debug build stalled in Gradle/`impellerc` due to the Mac Flutter toolchain and system policy service. The owner must resolve the toolchain issue; it requires owner sudo.
- **B2:** The phone was locked and unplugged. The owner must unlock it and connect USB.

The CLI-to-CLI account and messaging journey passed with the separate-device workaround, except for F1. No phone journey or two-phone exit check is proven. Push is not implemented (Increment 5).

## Rerun on the integrated branch (commit 9273d6a)

The server and CLI debug builds passed at `9273d6a`. A fresh Android debug APK, version 0.1.1, was built on the Mac and installed. The Gradle/toolchain block **B1** and phone access block **B2** were cleared for this rerun. One Android phone used a CLI account as its peer; this is not the two-phone release check.

| Step | Result | Observation |
|---|---|---|
| P0 | PASS | Fresh APK built. |
| P1 | PASS | Installed and launched; the previous session was signed out locally. |
| P2 | PASS | Server configured. |
| P3 | PASS | Sign-up, wrong code, resend, paste and verification worked; the resend snackbar was not captured. The guide said “Resend code” but the button says “Send a new code”. |
| P4 | PASS | Sign-out dialog, wrong password and sign-in worked; reconnect failed after sign-in (D1). |
| P5 | PASS | Opened a chat with the CLI peer. |
| P6 | PASS | Live messages arrived both ways; the same-profile CLI send guard refused the send. |
| P7 | PASS | History remained in order after force-stop and relaunch. |
| P8a | PASS | Offline send showed pending and the network banner. |
| P8b | PASS | Reconnection sent the message once. |
| P8c | PASS | A pending send survived force-stop and was sent once after relaunch. |
| P8d | PARTIAL | Two missed events were recorded on the server and CLI; phone UI catch-up was not observed. |
| P9 | NOT RUN | Final sign-out was not rerun; sign-out was exercised in P1 and P4. |

| CLI row | Result | Observation |
|---|---|---|
| 1 | PASS | Sign-up, wrong code, resend and verification. |
| 2 | PASS | Wrong password rejected; sign-in succeeded. |
| 3 | PASS | Lookup and opening the same chat twice. |
| 4a | PASS | Send was refused while listen held the same profile; the listener and session remained intact. |
| 4b | PASS | Live exchange using separate sender profiles. |
| 5 | PASS | Missed events arrived once in order after reconnect. |
| 6 | PASS | Send failed during server outage; listeners reconnected. |
| 7 | PASS | Ordered history and pagination after server restart. |
| 8 | PASS | Sign-out revoked only the current device. |
| 9 | PASS | Remote revocation cleared the listener's session. |

**In-band refresh:** the CLI listener renewed its access token without reconnecting and received a message live after the old token expired. Phone expiry was not tested.

**D1 — fixed in code; phone confirmation pending:** the rerun observed that after sign-out and sign-in in the same app process, sign-in succeeded but no chat socket opened and the app stayed at “Waiting for network…”. Force-stop and cold restart restored the connection. `1e3804d` retires a chat sync driver that ends by itself so the next session can start; `f462e2e` resumes a held engine pause on foreground sign-in while preserving the pause for background sign-in. Core relogin journey and lifecycle widget tests were added; the phone has not confirmed these fixes.

**Server observation — fixed in code:** during the rerun, `/v1/ws` returned 500 during database pool timeouts without a logged cause; the listener retried and caught up. `8f2d84b` adds sanitized storage-cause logging for upgrade 500s and outbox failures; `6109ea2` extends it to all PostgreSQL adapters. Logs use fixed operation/error-kind fields and validated SQLSTATE, excluding raw sqlx error text and bound values. Pool-timeout and redaction tests were added; the historical causes remain unavailable and no device rerun of the logging fix is claimed.

The CLI guard addresses the same-profile case; overlapping mobile reconnects and the full two-phone release check remain unverified. Push is not implemented.

## Phone rerun

1. Owner resolves B1, unlocks the phone and connects it by USB. Build and install a fresh debug app with `scripts/mobile-android.sh`; record its commit and build result. Use a test server and test accounts.
2. Follow [phone-test sections 3 and 4](phone-test.md#3-sign-up-with-an-email-code-account-a) for signup, verification and sign-in. Record each expected and actual result.
3. Use a second phone as required by [section 6](phone-test.md#6-chat-between-two-devices), or a separate CLI account as peer for a partial one-phone run. Open a chat, send and receive live, restart the app and verify history. Do not count the CLI substitution as the two-phone release check.
4. Follow [section 8](phone-test.md#8-offline-and-reconnect): send offline, reconnect, restart with a pending send, and receive missed messages once in order. Follow [section 7 step 8](phone-test.md#7-devices-list-and-sign-out) to sign out.
5. Record pass, fail or blocked for P0–P8, real revocation where feasible, and the CLI F1 guard: `relay send` must refuse while `relay listen` runs on the same config directory, and the listener must keep its session. Repeat the full phone-test on two physical phones for release evidence; delivered/read receipts wait for Increment 4.

<a id="final-run-commit-2051d03"></a>
## Last recorded phone run (commit 2051d03)

This records the last physical-phone QA run, pinned to commit `2051d03` (`2051d03c1ce87b47a0c991577dcb802bb12f0a6a`); later commits on the branch are not phone-tested here.

Server (`relay-server`), CLI (`relay`), and a fresh Android debug APK (`0.1.1`, versionCode 2, built via `scripts/mobile-android.sh --no-install`) were built from commit `2051d03` (`2051d03c1ce87b47a0c991577dcb802bb12f0a6a`). The run used a local loopback test server with a fresh migrated PostgreSQL database and local test mail service, three temporary CLI profiles (control profile `A` for account setup and P9 revocation, peer listener `B`, and peer sender `B2`), two test accounts (`account A` on the phone and `account B` on the CLI peer), and one physical phone running Android 17 (SDK 37) over `adb reverse` loopback forwarding.

Before the D1 rounds, after >3 minutes idle in the background, foregrounding Relay in the same process automatically refreshed its expired access token (`/v1/ws` 401 -> `/v1/auth/refresh` 200 -> `/v1/ws` 101).

| # | Step | Action | Expected | Actual | Result |
|---|---|---|---|---|---|
| 1 | Build + install + setup | Build `relay-server`, `relay`, and Android debug APK; install with `adb install -r`; enable `adb reverse` and stay-awake | All builds succeed; 0.1.1 installs; loopback forwarding active; Relay launches on Welcome | Server and CLI built cleanly; APK built (`0.1.1`, versionCode 2) and installed (`Success`); forwarding and stay-awake set; Relay launched cleanly on Welcome | PASS |
| 3a-1 | D1 regression (foreground gap) | Sign in as `account A`; open chat with `account B`; sign out from You; wait >2 min on Welcome; sign in again in the same process; `B2` sends a live message | Connects without lasting `"Waiting for network…"`; `/v1/ws` 101 in server log; live CLI message arrives | Signed out (`DELETE /v1/devices/{id}` 204), waited >2 min, signed back in within the same process: `/v1/auth/login` 200 -> `/v1/ws` 101; Chats connected with no offline banner; live CLI message arrived with unread badge `1` | PASS |
| 3d | Live smoke after re-login | Exchange live messages both ways between phone and CLI peer (`B`/`B2`) after D1 round 1, and repeat phone -> CLI after D1 round 2 | Live delivery in both directions | Phone received CLI message live; phone sends showed `Sent` check and arrived live on CLI listener `B` both before and after round 2 | PASS |
| 3a-2 | D1 regression (backgrounded gap) | Sign out from You; send Relay to the background; wait >2 min; foreground Relay in the same process; sign in again; `B2` sends a live message | Connects without lasting `"Waiting for network…"`; `/v1/ws` 101 in server log; live CLI message arrives | Signed out (`DELETE /v1/devices/{id}` 204), backgrounded for >2 min, foregrounded in the same process (`HOT` launch), signed back in: `/v1/auth/login` 200 -> `/v1/ws` 101; Chats connected immediately with no banner; live CLI message arrived with unread badge `1` | PASS |
| 3b | P8d catch-up on phone | On Chats (unread cleared), enable airplane mode and remove `adb reverse`; `B2` sends 2 messages; disable airplane mode and restore `adb reverse`; open chat | `"Waiting for network…"` banner while offline; after reconnect, both missed messages arrive once, in order | Offline banner `"Waiting for network…"` appeared while offline; after restoring connectivity and forwarding, `/v1/ws` 101 reconnected, Chats showed `2 unread messages` with no banner, and opening the chat displayed the `"New messages"` divider followed by both missed messages once, in order | PASS |
| 3c | P9 final sign-out (server revoke) | With phone open and connected, run `A revoke-device` on the phone device; `B2` then sends another message | App leaves chat and returns to Welcome; DB marks device revoked; post-revoke message does not reach phone | `revoke-device` exited 0 (`DELETE /v1/devices/{id}` 204); within 2 s phone returned to Welcome (`"This device was signed out. Sign in again to keep chatting."`); DB showed all phone devices `revoked=t`; 3 s after post-revoke CLI send, phone stayed on Welcome with no WS reconnect or fetch in server logs | PASS |
| S | `SEC-001` on server log | Scan full `relay-server` log (95 lines) for all 10 test message bodies, `v4.public`, `v4.local`, `access_token`, `refresh_token`, both passwords, and `WARN`/`ERROR` | 0 secret/body hits; 0 unexpected errors | 0 matches for all test message bodies, token prefixes/fields, and passwords; `WARN`/`ERROR` count: 0 | PASS |

### Outcome and remaining scope

- **D1 confirmed fixed on the phone:** Both the foreground signed-out gap (`3a-1`) and the backgrounded signed-out gap (`3a-2`) re-opened `/v1/ws` 101 in the same app process without a lasting `"Waiting for network…"` banner and received live CLI messages.
- **P8d and P9 now PASS:** Offline catch-up (`3b`) and remote device revocation (`3c`) both passed cleanly on Android 17.
- **No new defects observed.**
- **Scope note:** All temporary server/CLI processes, throwaway database state, and temporary test files were cleaned up after the run and phone power/network settings were restored. Because this run used one Android phone with a CLI peer and debug builds over local loopback, it does not replace a full two-phone release check; Increment 3 account deletion, Increment 4 receipts, and Increment 5 push notifications remain unimplemented, and mobile fixes committed after `2051d03` (`7519b05`, `a615f66`, `3ab1dec`, `aa2dd8b`, `d425ca5`, `f679c92`) are covered by automated tests rather than a separate phone rerun.
