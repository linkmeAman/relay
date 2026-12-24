# Relay MVP Delivery Plan — Five Increments

> **Note (2026-12-24):** ADR-031 replaced email link tokens with six-digit codes, and ADR-050 and ADR-051 replaced the `409 handle_taken` at registration (handles are claimed at verification, and the mailbox holder chooses the password). Parts of this plan predate those decisions.

**Status:** Planning document accompanying accepted [ADR-025](../adr/ADR-025-mvp-increments-and-cli-client.md) (owner decision 2026-12-08).
**Rule:** Deliver **one increment at a time**; start the next increment only after the project owner completes the exit check for the current one. Reordering execution does **not** alter, weaken, or waive any `G0`–`G8` gate criterion ([`12_release_gates.md`](../governance/12_release_gates.md), `REL-001`–`REL-048`, `REL-005`, `DEC-032`).

> **Decision (`DEC-001`, `DEC-004`, `DEC-005`):** [ADR-025](../adr/ADR-025-mvp-increments-and-cli-client.md) is accepted and authorizes `apps/cli` (`relay-cli`) and `crates/relay-network`.

---

## Increment 1 — Talk from the terminal

Run `relay-server` on the owner's Mac over local loopback or Wi-Fi/LAN with PostgreSQL and Mailpit, exercising real client transport through `apps/cli` (`relay-cli`) -> `relay-network` -> `relay-protocol` -> `relay-domain`.

### Increment 1a — Accounts

- **Scope:**
  - Server identity & auth HTTP API: `POST /v1/auth/register`, `POST /v1/auth/verify-email`, `POST /v1/auth/login`, `POST /v1/auth/refresh`, `POST /v1/auth/logout`, `POST /v1/auth/password-reset/request`, `POST /v1/auth/password-reset/confirm`, `GET /v1/devices`, `DELETE /v1/devices/{id}`, and `GET /v1/users/by-handle/{handle}` (`200 {user_id, handle}` for verified non-deleted users; `404 not_found` otherwise; email never exposed).
  - `relay-network` HTTP client (`reqwest` + `rustls`) and `apps/cli` account subcommands with dev-only `0600` session file storage.
- **What you can do when it is done:**
  - Start PostgreSQL, Mailpit, and `relay-server` locally on your Mac.
  - Register accounts from the terminal, inspect verification emails in Mailpit, verify email addresses, and log in (creating a device and session saved locally).
  - Look up another user by handle (`@bob`), refresh access/refresh tokens, list active devices, revoke a device, reset a forgotten password (revoking all sessions), and log out.
- **Exit check (manual steps the owner runs):**
  1. Start local PostgreSQL and Mailpit, run migrations, and launch `relay-server`.
  2. Run `relay-cli register` for two handles (e.g., `alice` and `bob`); verify `alice`'s duplicate handle returns `409 handle_taken` and duplicate email returns `202` with no second email in Mailpit.
  3. Open Mailpit, copy each six-digit verification code, and run `relay verify --email <email> <code>`; confirm login fails (`403 email_not_verified`) before verification and succeeds after.
  4. Run `relay-cli lookup bob` (verifying email is absent), `relay-cli devices list`, `relay-cli refresh`, `relay-cli devices revoke <id>`, `relay-cli password-reset` (request + confirm, verifying old sessions fail), and `relay-cli logout`.
- **Gate criteria moved forward:**
  - **G2 `REL-014`:** Enforces handle + password + verified email registration, with 30-minute verification codes and 15-minute password reset codes per `ADR-031`.
  - **G2 `REL-015`:** Refresh-token rotation (30-day hashed opaque tokens) and family-reuse revocation tested against real PostgreSQL.
  - **G2 `REL-017`:** Server identity migrations and `SQLX_OFFLINE=true` offline query verification green.
  - **G2 / G4 foundation (`SEC-013`, `REL-024`):** Device listing and DB-level device/session revocation endpoints operational (live WS kick arrives in 1b).

### Increment 1b — Chat

- **Scope:**
  - Pull forward the `G3` durable 1:1 send path ([`docs/design/g3-send-path.md`](../design/g3-send-path.md), superseding the `G2`-only non-durable relay note): 1:1 conversations, atomic send transaction (idempotency key, per-conversation `sequence_number`, `user_events` log, transactional outbox + in-process `WakeBus`), paged REST/WS history catch-up (`sync.hello` / `sync.caught_up` / `sync.reset_required`), `/v1/ws` `Authorization: Bearer` upgrade + in-band `auth.refresh`, and immediate `4002` WS close on logout, device revoke, or password reset via `ConnectionRegistry`.
  - `relay-network` WebSocket client (`tokio-tungstenite`) and `apps/cli` interactive chat commands.
- **What you can do when it is done:**
  - Open two terminals (on one Mac or two Macs on the same Wi-Fi/LAN), create/open a 1:1 conversation with another verified user by handle, and chat in real time over `/v1/ws`.
  - Close one terminal while the other sends messages, restart the server or reconnect the offline terminal, and catch up all missed messages in exact server `sequence_number` order without duplicates.
  - Revoke an active terminal session from another login and watch the open WebSocket drop immediately with close code `4002`.
- **Exit check (manual steps the owner runs):**
  1. Launch two `relay-cli` sessions (`alice` and `bob`) pointed at `relay-server` (test both localhost and a second Mac over LAN).
  2. Create a 1:1 conversation from `alice` to `bob` and exchange messages live; verify server-assigned ordering and persistence across a `relay-server` restart.
  3. Quit `bob`'s CLI, have `alice` send several messages (and optionally kill/restart `relay-server` mid-stream), then reconnect `bob` and confirm all missed messages appear once in order.
  4. Log `bob` in on a second terminal, revoke terminal 1's device, and confirm terminal 1 disconnects immediately (`4002`) and cannot reconnect with the revoked token.
- **Gate criteria moved forward:**
  - **G2 `REL-016`:** Two authenticated clients connect via `Authorization: Bearer` WS upgrade + in-band `auth.refresh` and exchange messages through `relay-server` (satisfied with durable storage rather than ephemeral relay).
  - **G3 `REL-018`:** Idempotency and `idempotency_conflict` enforcement on `(sender_id, client_message_id)`.
  - **G3 `REL-019`:** 100 parallel sends to one conversation produce unique, gapless `1..=100` `sequence_number` values against real PostgreSQL.
  - **G3 `REL-020`:** Outbox crash durability (`FOR UPDATE SKIP LOCKED`) verified (multi-instance Redis `WakeBus` repair tests complete when Redis wake-up adapter is wired).
  - **G3 `REL-021` (partial — sync):** Disconnected catch-up over `user_events` and `sync.reset_required` path (explicit delivery/read receipt cursors finish in Increment 4).
  - **G4 `REL-024` (single-instance):** Live WebSocket close `4002` on device/session revocation via in-process `ConnectionRegistry` (Redis pub/sub cross-instance fanout completes with Redis wiring).

---

## Increment 2 — Flutter app (Android + iOS)

- **Scope:** Complete `G1` risk spikes (bridge, push, Android/iOS SQLCipher cross-compile; `REL-010`–`REL-013`), build the shared client engine (`relay-storage` SQLCipher, `relay-sync`, `relay-core`, `relay-bridge`), and ship the core Flutter app (`apps/mobile`) for auth, handle lookup, conversation list, and 1:1 offline/online chat using `relay-network`.
- **What you can do when it is done:**
  - Install and run the Relay Flutter app on physical Android and iOS devices (and simulators).
  - Register, verify email, log in (storing refresh token in Keychain/Keystore and encrypted local DB via SQLCipher), open 1:1 conversations, compose messages while offline (`pending_sends`), and sync automatically on reconnect or app hot restart.
- **Exit check (manual steps the owner runs):**
  1. Install the app on a physical Android phone and a physical iOS device (or simulator) pointed at `relay-server`.
  2. Register/verify/log in as `alice` on Android and `bob` on iOS; start a 1:1 chat and exchange messages live.
  3. Enable airplane mode on `alice`, send 3 messages (verify local pending state), kill/relaunch or hot-restart the app, restore Wi-Fi, and verify all 3 messages sync once in order on both devices.
  4. Verify `bob` on mobile can also chat seamlessly with a `relay-cli` session.
- **Gate criteria moved forward:**
  - **G1 `REL-010`, `REL-011`, `REL-012`, `REL-013`:** Bridge spike, push spike, Android/iOS SQLCipher CI build, and confirmed `ADR-018` runtime ownership.
  - **G5 `REL-027`, `REL-028`, `REL-029`:** Protocol golden fixtures, `flutter_rust_bridge` codegen drift check, `relay-core`/`relay-sync` `proptest` harness (offline, duplicate, reorder, gap, reset), and lossless SQLCipher migrations preserving `pending_sends`.
  - **G6 `REL-030` & `REL-031` (core messaging/offline):** `flutter analyze`, `check_dart_architecture.py`, widget tests, and two-physical-device persistent + offline/reconnect messaging.

---

## Increment 3 — Multi-device polish

- **Scope:** Multi-device history/event synchronization across a user's active devices, mobile Device Management screen (`GET /v1/devices`, `DELETE /v1/devices/{id}`), 5-device limit UX (`409 device_limit`), close-code UX (`4002` local sign-out, `4003` update required, `> 2 s` connecting banner), and account deletion tombstone flow (`ADR-022` `"Deleted user"`).
- **What you can do when it is done:**
  - Use the same account simultaneously on multiple devices (e.g., phone + tablet, or mobile + `relay-cli`) with consistent sent/received history.
  - Inspect active devices from the mobile app, revoke a secondary device and watch it sign out immediately (`4002`), and delete an account cleanly while counterpart history shows `"Deleted user"`.
- **Exit check (manual steps the owner runs):**
  1. Sign into `alice` on two devices and `bob` on a third; send messages from both `alice` devices and `bob` and confirm all devices converge.
  2. Open Settings -> Devices on `alice` device 1, revoke device 2, and verify device 2 immediately receives `4002`, clears local session state, and navigates to sign-in.
  3. Attempt to log in a 6th active device for `alice` and verify the `device_limit` UI handling; revoke one device and confirm the 6th login succeeds.
  4. Delete a test account and confirm its sessions/devices are removed, login fails uniformly, and `bob` sees `"Deleted user"` attribution.
- **Gate criteria moved forward:**
  - **G6 `REL-030` (UX/a11y):** Close-code UX (`4002`, `4003`, `> 2 s` connecting banner), semantics labels, and 200% text scaling.
  - **G6 `REL-032`:** Physical-device device listing, secondary-device revocation (`4002`), and account deletion verified.
  - **G7 `REL-041` (account tombstone):** Verifies `ADR-022` account deletion semantics end to end before tester release.

---

## Increment 4 — Read receipts

- **Scope:** Implement explicit delivery (`message.delivered`) and read (`message.read`) receipt cursors per `ADR-016`: server `receipts` module (`conversation_members.last_read_sequence` via `ARC-023`), client engine receipt tracking in `relay-sync`/`relay-storage`, and per-message status indicators in Flutter UI.
- **What you can do when it is done:**
  - See accurate `sending` -> `sent` -> `delivered` -> `read` state transitions for sent messages across devices, updated only by explicit client cursor acknowledgements rather than socket presence.
- **Exit check (manual steps the owner runs):**
  1. Put `bob`'s app offline/disconnected, send a message from `alice`, and confirm status stays `sent`.
  2. Bring `bob` online on the conversation list without opening the chat thread; confirm `alice`'s message advances to `delivered` (and not `read`).
  3. Open the chat thread on `bob`'s device; confirm `alice`'s message advances to `read` across all of `alice`'s active devices.
- **Gate criteria moved forward:**
  - **G3 `REL-021` (complete):** Completes explicit delivery and read receipt cursor tests alongside `user_events` catch-up and reset.
  - **G5 `REL-028` (receipts):** Covers receipt state reconciliation in `relay-sync`.
  - **G6 `REL-031` (receipts):** Completes delivery/read state verification on two physical devices.

---

## Increment 5 — Push notifications

- **Scope:** Implement background wake-up delivery (`ADR-011`): APNs and FCM server adapters under `infrastructure/push/`, outbox `'push'` row publishing for non-sender members (`BE-011`), mobile push token registration (`devices`), and Flutter/engine lifecycle pause (`CE-047`, no background WebSocket) -> push wake-up -> `resume()` sync.
- **What you can do when it is done:**
  - Background or close the mobile app (`Paused`), receive a content-free APNs/FCM wake-up notification when someone messages you (`SEC-029`), and tap/open the app to see the new message immediately synced.
- **Exit check (manual steps the owner runs):**
  1. On physical Android (FCM) and iOS (APNs) devices, log in and confirm push tokens register with `relay-server`.
  2. Background or force-close `bob`'s app (`Paused`) and send a message from `alice`.
  3. Confirm a notification arrives on `bob`'s device, verify server/push logs and payloads contain zero message body (`SEC-029`), tap the notification, and confirm the thread opens with the synced message.
- **Gate criteria moved forward:**
  - **G6 `REL-031` (complete):** Completes content-free push wake-up on two physical devices, closing all `G6` product criteria.
  - **G3 `REL-020` (complete with Redis/outbox):** Completes `'push'` outbox delivery alongside `'wake'`.
  - **G7 `REL-044`:** Full `doc 01 §10` MVP capability checklist now runnable end to end.

---

## Gate criteria reconciliation (what remains after Increment 5)

Delivering increments 1–5 lets the owner test every user-facing MVP capability early, while preserving all `G0`–`G8` release gates (`REL-001`–`REL-048`):

| Gate | Moved forward by increments | Remaining gate deliverables before sign-off |
|---|---|---|
| **G0** (`REL-006`–`REL-009`) | Already signed off (`docs/gates/G0.md`) | — |
| **G1** (`REL-010`–`REL-013`) | Completed as entry to Increment 2 | Assemble `docs/gates/G1.md` with owner device/spike sign-off before production `relay-core`/`relay-bridge` |
| **G2** (`REL-014`–`REL-017`) | Completed across Increment 1a + 1b | Assemble `docs/gates/G2.md` with real-Postgres integration & `SQLX_OFFLINE=true` evidence |
| **G3** (`REL-018`–`REL-021`) | Core in 1b; receipts in 4; push outbox in 5 | Assemble `docs/gates/G3.md` once Redis `WakeBus` repair (`REL-020`) and receipt tests (`REL-021`) pass |
| **G4** (`REL-022`–`REL-026`) | Live `4002` revocation in 1b / 3 | Hosting/budget Q4 (`REL-022`), rate & payload limits (`REL-023`), `/healthz`/`/readyz`/metrics/redaction (`REL-025`), Redis multi-instance revocation, 1,000-conn `k6` baseline (`REL-026`) |
| **G5** (`REL-027`–`REL-029`) | Completed in Increment 2 (+ receipts in 4) | Assemble `docs/gates/G5.md` with golden fixture, codegen drift, `proptest`, and SQLCipher fixture evidence |
| **G6** (`REL-030`–`REL-032`) | Completed across Increments 2–5 | Assemble `docs/gates/G6.md` with physical-device logs and CI/widget evidence |
| **G7** (`REL-001`, `REL-033`–`REL-044`) | Functional MVP complete at Increment 5 | Soak (`REL-033`), 13 failure modes (`REL-034`), redacted crash reporting (`REL-035`), dashboards/alerts (`REL-036`), deploy/rollback (`REL-037`), backup/restore drill (`REL-038`), security review (`REL-039`), 5 runbooks (`REL-040`), retention/parked deletion (`REL-041`), zero prohibited/expired waivers (`REL-042`), SLOs (`REL-043`) |
| **G8** (`REL-045`–`REL-048`) | Post-tester release | Re-evaluate `ADR-013` / Q3 (`REL-045`), store privacy forms (`REL-046`), prod push creds (`REL-047`), legal GDPR/erasure review (`REL-048`) |
