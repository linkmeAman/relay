# Device run 2026-12-22: phone journey at 2a73c90

This run records what works on the physical phone at `main` `2a73c90`. That commit includes the background registration email (#35), the WebSocket rate limits (#36), and the client waiting out `rate_limited` on the open connection (#37). The phone was account A and the CLI was account B. Every phone row passed. One phone with a CLI peer, on debug builds over USB loopback, is partial evidence: it does not replace the two-phone release check in [phone-test.md](phone-test.md).

## Commits

| Artifact | Commit | Build |
|---|---|---|
| Server (`relay-server`) and CLI (`relay`) | `2a73c90d639a9368002b13d459b5d8ca0ab1f6a9` | `cargo build -p relay-server -p relay-cli` (debug): exit 0, clean worktree |
| Android debug APK (`dev.relay.app` 0.1.1, versionCode 2) | `2a73c90d639a9368002b13d459b5d8ca0ab1f6a9` | `scripts/mobile-android.sh --no-install`: exit 0 (arm64 `librelay_bridge.so` 16 s, Gradle `assembleDebug` 42 s); installed with `adb install -r` |

## Environment

- Local test server on a non-default loopback port, reached from the phone through `adb reverse` (phone port 8080). It used a fresh, migrated PostgreSQL database, the local test mail service, and a signing key from `relay-server keygen`.
- Accounts follow the roles in [test-accounts.md](test-accounts.md):
  - `A` on the phone, plus an `A-ctl` CLI profile used only for the remote revoke.
  - `B` as a CLI listener, with sender profiles `B2`, plus two more `B` profiles for the flood.
  - Passwords were random, kept outside the repository, and passed on stdin.
- Phone: model A024, Android 17 (SDK 37), over USB.
  - Before the run: stay-awake off, 2-minute screen timeout, screensaver on, airplane mode off, Wi-Fi and mobile data on.
  - For the run, with owner approval: screen timeout 30 minutes, screensaver off, `svc power stayon usb`.
  - Afterwards every value was restored and checked: timeout 120000, screensaver 1, stay-awake 0, airplane mode 0, Wi-Fi and data on.
- Raw evidence (build logs, CLI transcripts, screenshots, logcat, timing) is kept outside the repository.

## Phone results (account A on the phone, account B on the CLI)

| Row | Step | Result | Note |
|---|---|---|---|
| P0 | Build and install the APK at `2a73c90` | PASS | `adb install -r` succeeded |
| P1 | Cold start | PASS | Cold launch onto Welcome ("Pass it on."), server chip `127.0.0.1:8080`, no error |
| P2 | Set server | PASS | Server sheet, Save, then snackbar "Server saved." |
| P3 | Sign-up with email code | PASS | Username, email and password steps; code step with masked email and countdown. A wrong code gave the banner "That code didn't work…" and cleared the field. "Send a new code" after the countdown showed the snackbar and a second email arrived. The correct code verified automatically at 6 digits, then signed in to the empty Chats ("Welcome, @…!"). Paste was not tested |
| Pb | Registration email arrives promptly (#35) | PASS | The test mail service received the code 27 ms after the `/v1/auth/register` 202 |
| P4 | Sign-out and sign-in | PASS | "Sign out of this device?" dialog, then Welcome with no banner (device revoked, 204). A wrong password gave "Wrong username or password.", and the form stayed usable. The correct password signed in (`/v1/auth/login` 200, socket connected) |
| P5 | New chat | PASS | Unknown handle: "No one's using @…". Own handle: "That's you!". Known handle: "Tap to start chatting", opening "Say hi to @…". Back listed the chat with "No messages yet" |
| P6 | Live messages both ways | PASS | Three quick phone sends showed "Sent" and arrived live on the CLI listener in order. A CLI send appeared live in the open chat. From Chats, a CLI send showed "1 unread message" |
| P7 | History after force-stop | PASS | After force-stop and cold relaunch, all messages were shown in order |
| P8a | Offline send | PASS | With airplane mode on and `adb reverse` removed: a "Sending" clock and "Waiting for network…" |
| P8b | Back online | PASS | Turned to "Sent" within about 2 s; exactly one copy on the server and the CLI |
| P8c | Pending send survives force-stop | PASS | With the server stopped: "Sending", then force-stop. After the server restart and a cold relaunch it was sent once (one copy in history and on the listener). See O3 for why the server was stopped |
| P8d | Receive after an offline gap | PASS | App in the background while `B2` sent 2: on return Chats showed "2 unread messages", and the chat showed the "New messages" divider, then both once, in order. App force-stopped while `B2` sent 3: on relaunch, "3 unread messages", then all three once, in order |
| P8s | Server restart with the phone connected | PASS | "Waiting for network…" while the server was down. The banner cleared about 14 s after the restart, and the next CLI message arrived live |
| Pa | Rate limits on the phone (#36, #37) | PASS | See "Rate limits" below |
| P8r | Rapid airplane on/off (ADR-040) | PASS (limited) | Five fast airplane-mode and `adb reverse` toggles: one socket reconnect, no sign-out, live delivery continued. See ADR-040 below |
| P9 | Remote revoke from the CLI | PASS | `A-ctl` ran `revoke-device` on the phone's device. Within about 3 s the phone showed Welcome with "This device was signed out. Sign in again to keep chatting.", and a later CLI message did not reach it |
| PS | `SEC-001`: app logcat | PASS | 1,890 lines from the Relay processes: 0 hits for message bodies, handles, test emails, `v4.public`, `v4.local`, `access_token`, `refresh_token`, `Bearer` or passwords |
| SS | `SEC-001`: server log | PASS | 337 lines: same search, 0 hits; 0 WARN or ERROR lines |

The CLI same-profile guard still holds: `relay send` on the listener's profile was refused without opening a socket.

## Rate limits

The server limits each user to a burst of 20 sends, refilled at 5 per second (`server/relay-server/src/transport/ws/rate_limit.rs:41`).

- **B floods A:** three `B` CLI profiles sent 45 messages in parallel. The server accepted 23 and refused 22 with `rate_limited` and a `retry_after` of about 126–190 ms. The CLI's `send` reports this and exits non-zero without retrying, which is expected: #37 changed the client core, not the CLI. The phone received the 23 accepted messages live, in server order, with no banner and no sign-out.
- **A bursts 25:** with the server stopped, the phone queued 25 messages. After the server restarted, all 25 were accepted once, in order, over one socket connection, and every phone bubble turned to "Sent". The acceptance times show the client waiting out the limit on the open connection:
  - The first 21 were accepted within about 250 ms (the burst plus the refill).
  - The last four followed at gaps of 220, 264, 66 and 199 ms, which matches the 5-per-second refill.
  - There was no reconnect, no "offline" banner and no sign-out.
  - Neither the app nor the server logs `rate_limited` events, so this timing is the evidence.

## ADR-040 reconnect replacement

During the airplane toggles the phone opened one new socket for its device, and its session survived. At this commit the server still closes a replaced socket with `4002` (`server/relay-server/src/transport/ws/registry.rs`, the `previous.revoke.cancel()` in `admit`). This run cannot show whether the server still held the old socket when the new one arrived. Over `adb reverse`, airplane mode and removing the reverse do not reliably close an established loopback socket (O3), so a true half-open overlap was not produced. A server-side probe would need the phone's device credentials, and copying them out of the phone was not allowed, so it was skipped. ADR-040 is still **Proposed**, and the overlap case is still unverified.

## Findings

- **No product defects found** at `2a73c90` in the phone journey.
- **O2 (from the 2c116c6 attempt) is fixed:** at `2c116c6`, a register request cancelled after commit lost its verification email. At `2a73c90` the email goes through the tracked background sender (#35). Both phone and CLI sign-ups received their code at once.
- **O3 — over USB loopback, going "offline" is unreliable:** in P8a, airplane mode plus `adb reverse --remove` dropped the socket. In P8c and P8d the same steps left the established socket working for more than 30 s. Rows that need a dropped connection therefore stopped the server instead (P8c) or used a backgrounded or force-stopped app (P8d). This is test-harness behavior, not an app defect.
- **Harness notes:**
  - The password manager's autofill sheet appears when a field gets focus and has to be dismissed.
  - After an error banner, bulk `adb shell input text` can lose characters. The banner disappears on the first character, and the rest are lost.
  - Both are now in [test-accounts.md](test-accounts.md).

## History: first attempt at 2c116c6

Earlier the same day, the server, CLI and APK were built at `2c116c6`.

- **CLI journey:** rows 1–9 passed, covering sign-up, sign-in, lookup and open, the same-profile guard, live exchange, offline catch-up, server outage, history, sign-out and remote revoke. The server-log `SEC-001` scan was clean.
- **O1 (environment):** the 8 GB host was nearly out of swap while another lane compiled, so database statements took 1–4.5 s.
- **O2:** a register request cancelled after commit lost its verification email.
- **Phone:** the phone was locked at the start, then dropped off USB. After the owner reconnected it, only install and cold start ran before the charging screensaver locked it again. The owner then approved the temporary screen settings used in this run.
