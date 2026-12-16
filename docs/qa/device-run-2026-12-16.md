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
