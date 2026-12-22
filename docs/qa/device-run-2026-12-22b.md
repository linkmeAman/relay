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
