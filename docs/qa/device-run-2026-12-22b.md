# Device run 2026-12-22b: HTTP rate limits at 1357a6f

This run checks branch `feat/http-rate-limits` at `1357a6f`. That commit contains PR #40 (a registration with a taken email costs the same as a new one) and PR #41 (HTTP 429 limits on login, registration and WebSocket connects, using rolling windows and `Retry-After`).

All server-side checks ran from the CLI. **The phone steps are pending a device:** the phone was not connected, because the owner was travelling and the Mac was on a mobile hotspot. The debug APK is built and ready for those steps.

## Commits

| Artifact | Commit | Build |
|---|---|---|
| Server (`relay-server`) and CLI (`relay`) | `1357a6f` (`feat/http-rate-limits`, not yet on `main`) | `cargo build -p relay-server -p relay-cli` (debug): exit 0, clean detached worktree |
| Android debug APK (`dev.relay.app` 0.1.1, versionCode 2) | `1357a6f` | `scripts/mobile-android.sh --no-install`: exit 0 (arm64 `librelay_bridge.so` 2 min 4 s, Gradle `assembleDebug` 113 s), using cached dependencies only. Not installed |

The APK had to be rebuilt as well, because `relay-protocol` gained `HttpErrorCode::RateLimited`.

## Environment

- Local test server on a non-default loopback port. It used a fresh, migrated PostgreSQL database, the local test mail service, and a signing key from `relay-server keygen`.
- Every client is on the loopback interface, so all of them share one client IP. That includes the phone when it reaches the server through `adb reverse`. Limits keyed per IP therefore apply to the CLI and the phone together.
- Test accounts follow the roles in [test-accounts.md](test-accounts.md):
  - `B` (listener and sender profiles) is the peer.
  - A separate verified account is the login-limit target.
  - Two more registrations fill the registration window.
  - Account `A` for the phone is reserved but not yet registered.
- Raw evidence (CLI transcripts, server log, timings) is kept outside the repository.

## Server-side results (CLI)

| Row | Check | Result | Observation |
|---|---|---|---|
| R1 | Login limit: 10 wrong passwords, then an 11th attempt (`SEC-018`) | PASS | Attempts 1–10 returned 401 `invalid_credentials`. The 11th used the **correct** password and still got 429. A follow-up request showed `HTTP 429`, `Retry-After: 898` and `{"code":"rate_limited"}`. The CLI printed `rate_limited: The server could not complete the request; try again later.` |
| R2 | A different handle on the same IP still logs in | PASS | During the lockout, account `B` logged in (200) from the same loopback IP. An unknown handle got a normal 401, so the key is per handle and IP |
| R3 | Registration limit: 5 per hour per IP, then a 6th, then a malformed body (`SEC-019`) | PASS | The window counted 5 accepted requests: `B`, the taken-email request (R5) and three new handles. The 6th got 429; the CLI printed the same `rate_limited` line as R1. A malformed JSON body after that also got 429 with `Retry-After: 2496`, which is the time until the first counted request left the hour. Every request counts, and the limit is checked before the body is read |
| R4 | WebSocket connect limit: 20 per minute per IP (`SEC-021`) | PASS | B's listener plus 19 `relay send` connects were admitted (101). The 21st and 22nd got 429. An upgrade with no token also got 429 (`Retry-After: 47`), so the limit is checked before authentication. The listener that was already connected kept receiving live through the block |
| R4b | Recovery after the WebSocket window | PASS | Unauthenticated probe upgrades every 3 s got 429, then 401 at exactly 60 s after the oldest admitted connect. The 429s did not extend the window. A listener restarted after that reconnected and received a message live |
| R5 | Registration with a taken email (#40) | PASS | Registering a new handle with an existing account's email got 202 in 0.68 s; new registrations took 0.55–0.67 s. No email reached the test mail service. The users table was unchanged (same row digest before and after), with no new user and no new code row |
| S | `SEC-001`: server log | PASS | 111 lines. No message bodies, handles, test emails, passwords, `v4.public`, `v4.local`, `access_token`, `refresh_token` or `Bearer`. The only IP is the server's own bind address in the startup line. Limited requests appear only as the usual `route` and `status` request line, with no IP, handle or key logged. 0 WARN or ERROR lines |

## Phone rows (pending device)

| Row | Step | Result |
|---|---|---|
| P1 | Regression: sign-up with code, sign in and out, live chat both ways, history after force-stop, offline send | PENDING DEVICE |
| P2 | Login limit from the phone: 10 wrong passwords, then an 11th. Record what the app shows; no sign-out, loop or crash; a different handle still signs in | PENDING DEVICE |
| P4 | Phone's live connection recovers after the WebSocket connect window | PENDING DEVICE |
| PS | `SEC-001`: app logcat | PENDING DEVICE |

When resuming, note that the limits are in memory and shared by every loopback client. The registration window used in this run blocks the phone sign-up until the hour passes, unless the server is restarted.

## Findings

- **No server defects found.** Each limit returns 429 `rate_limited` with `Retry-After`, uses rolling windows, keys as documented, and logs nothing sensitive.
- **CLI-1 — the CLI does not recognise a 429 on the WebSocket upgrade:** `relay send` prints `disconnected: WebSocket connection lost; try again.`, and `relay listen` gives up after its 5 reconnect attempts in about 13 s, well inside a 47 s `Retry-After`. Neither reads `Retry-After`. Development-tool behaviour, recorded for triage.
- **CLI-2 — `rate_limited` on login and registration prints a generic line** with no wait time.
- **Client core observation:** an upgrade 429 maps to a generic socket error in `relay-network` (only 401 is mapped specially), so the client core waits with its normal backoff, not `Retry-After`. Because the core has no attempt cap, the phone should still recover once the window passes; P4 will confirm this on the device.

## Follow-up: ADR-047 login delay and single in-flight login at 8a15d5c

The server and CLI were rebuilt at `8a15d5c` (#41 with the ADR-047 failure delay and one login attempt in flight per key; no APK) and run against a fresh, migrated database. Two fresh accounts, `D1` and `D2`, were registered and verified. All checks ran from the CLI or direct HTTP requests on loopback.

| Row | Check | Result | Observation |
|---|---|---|---|
| L1 | Delay grows after each credential failure (`SEC-018`, ADR-047) | PASS | For one account: each wrong password got 401 `invalid_credentials`, and an immediate retry got 429 `rate_limited` with `Retry-After` 1, 2, 4, then 8 after failures 1–4. Each retry after waiting the given time was admitted. Early refusals answered in about 1 ms and did not extend the delay |
| L2 | A success resets the streak | PASS | After waiting out the 8 s delay, the correct password got 200. A wrong password immediately after got 401, and the next immediate retry got 429 with `Retry-After: 1`, so a new streak started |
| L3 | Unknown handle looks the same | PASS | An unregistered handle showed the same pattern: 401, then 429 with `Retry-After` 1, 2, 4. 401 responses took 229–243 ms, against 226–330 ms for a real account, so timing does not reveal whether the account exists |
| L4 | Concurrent attempts admit one at a time | PASS | Five wrong-password logins for one account, released together: exactly one got 401 and four got 429 with `Retry-After: 1`. A second round after the delay gave the same result, and the four losers again got `Retry-After: 1`, because they were refused for the attempt in flight, not by the streak delay |
| L5 | Regression: register, verify, login, live chat | PASS | Both accounts registered (202), verified and logged in on two CLI profiles each. One chat, then live messages in both directions, each received once by both listeners |
| L6 | `SEC-001`: server log | PASS | 51 records. No message bodies, handles, test emails, passwords, tokens or `Bearer`. The only IP is the server's bind address in the startup line. 0 WARN or ERROR. Login statuses: 10 × 401, 16 × 429, 5 × 200, exactly as the steps predict |

**Observation LOG-1:** during the concurrent logins (L4), two JSON request-log records were written onto one line with a single newline after both. The content is clean, but a strict line-by-line JSON log parser fails on that line. Recorded for triage. It does not affect `SEC-001`.

## Phone run at main 9dc884e

The pending phone rows were run on `main` at `9dc884e` (#40 and #41 merged). The server, CLI and debug APK were all built from that commit using cached dependencies only, and the APK was installed with `adb install -r`. The server ran on a fresh, migrated database, and the phone reached it through `adb reverse`. Account `A` was on the phone and account `B` on the CLI (listener and sender profiles).

The Mac was on the phone's mobile hotspot, so airplane mode was never used. Offline was produced by stopping the server. Temporary screen settings (30-minute timeout, screensaver off, stay awake on USB) were applied with the owner's approval. All of them were restored and checked afterwards: timeout 120000, screensaver 1, stay-awake 0, airplane mode 0, Wi-Fi and data on.

| Row | Step | Result | Observation |
|---|---|---|---|
| P1 | Sign-up with email code | PASS | Cold start onto Welcome. Username, email and password steps, then the code step. The code arrived 268 ms after the register 202, verified automatically at 6 digits, then signed in to the empty Chats. Exactly one register request was sent |
| P1b | Sign out and sign in | PASS | Sign-out returned to Welcome. Sign-in with the correct password got login 200 and opened Chats |
| P1c | Live chat both ways | PASS | A phone message showed "Sent" and arrived live on the CLI listener. A CLI message appeared live in the open chat |
| P1d | History after force-stop | PASS | After force-stop and cold relaunch, both messages were shown in order |
| P1e | Offline send | PASS | With the server stopped: a "Sending" clock and "Waiting for network…". After the restart the message turned "Sent" and arrived exactly once. That took about 43 s after the restart, because the client's backoff had grown during the outage of about 15 s |
| P2 | Login delay and limit on the phone (`SEC-018`, ADR-047) | PASS (UI-1) | The server answered wrong password 401, wrong password 401, then 429 for a second tap 0.5 s later. After waiting, a wrong password got 401 again, then the correct password got 200. The app made exactly one request per tap (no loop), did not sign out or crash, and kept the form usable. **For 429 the banner reads "Something went wrong on our side. Try again."** (see UI-1) |
| P4 | WebSocket connect window while backgrounded (`SEC-021`) | PASS | With Relay in the background, CLI sends filled the 20-per-minute window, and the next connect got 429. Relay was foregrounded at 16:33:05 UTC. The window reopened at 16:33:37, 60 s after the oldest admitted connect (the phone's own sign-in). The phone's refused attempts in between got 429. The phone reconnected at 16:33:54, about 50 s after foregrounding and 17 s after the window reopened, with no sign-out. All 20 messages sent during the block then showed as unread, and a new CLI message arrived live |
| PS | `SEC-001`: app logcat | PASS | 1,408 lines from the Relay processes: no message bodies, handles, test emails, tokens or passwords. The only IP is the debug-only Dart VM service line. Warnings are Android framework messages (input connection, typeface) |
| SS | `SEC-001`: server log | PASS | 162 lines, same search, 0 hits. The only IP is the server's own bind address at startup. The 9 WARN lines are sqlx slow-statement and slow-acquire timings with SQL text only, caused by host memory pressure |

**UI-1 — login rate limit shows a misleading message:** on `rate_limited` (429) at sign-in, the app shows "Something went wrong on our side. Try again.", which suggests a server fault. It doesn't say to wait, and it ignores `Retry-After`. Login otherwise behaves correctly. Recorded for triage: the app should map `rate_limited` to a "wait and try again" message.

**Observation — WebSocket recovery waits on backoff, not `Retry-After`:** consistent with the client-core observation above, the phone reconnected about 17 s after the window reopened. Recovery is reliable, but a client that honoured `Retry-After` would return sooner.
