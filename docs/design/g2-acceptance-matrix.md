# G2 Acceptance Test Matrix

> **Note (2026-12-24):** ADR-031 replaced email link tokens with six-digit codes, and ADR-050 and ADR-051 replaced the `409 handle_taken` at registration (handles are claimed at verification, and the mailbox holder chooses the password). The cases below retain the earlier specification.

Lane G · task T1 (IDEA/DOC) · branch `g2/t1` · base `dev/g2` @ `806cba3` · document only (<= 220 lines).
Sources: `g2/CONTEXT.md` (§2, §5, §6, §8); `ADR-017`, `ADR-022`, `ADR-023`, `ADR-024`; `crates/relay-protocol/src/lib.rs` (`CloseCode`, `limits::MAX_ACTIVE_DEVICES`); `docs/governance/12_release_gates.md` (`REL-014`..`REL-017`), `09_security_privacy.md` (`SEC-*`), `10_testing_quality.md` (`TST-*`), `05_protocol.md` (`PRO-*`), `04_backend.md` (`BE-030`, `BE-035`).

Conventions:
- Error responses use `{"code": "<snake_case>", "message": "<fixed string>"}` (`CONTEXT.md` §6, §8) and never echo inputs or internal causes (`SEC-001`).
- Time and IDs come from injected `Clock` and `IdGenerator` traits (`TST-003`); async expiry/grace checks use `tokio::time::pause` (`TST-004`).
- External email delivery uses a local `EmailSender` test double (`ADR-023`, `ADR-024`, `TST-005`), never real SMTP.

## 1. `POST /v1/auth/register`

| Case ID | Precondition | Request | Status + Code | DB & Email Double Assertions | Rules |
|---|---|---|---|---|---|
| `REG-01` | Handle & `lower(email)` unused | `{handle: "Alice_1", email: "A@ex.com", password}` (10..=128 scalars) | `202` | `users` row (`handle='alice_1'`, `email='A@ex.com'`, `email_verified_at IS NULL`, Argon2id `password_hash`); `email_tokens` row (`purpose='verify_email'`, SHA-256 `token_hash`, `expires_at=now+24h`, `used_at IS NULL`); email double: 1 `verify_email` sent | `ADR-023`, `ADR-024`, `SEC-002`, `BE-030`, `TST-003` |
| `REG-02` | `alice_1` already exists | `{handle: "ALICE_1", email: "other@ex.com", password}` | `409 handle_taken` | No new `users` or `email_tokens` row; email double: none sent | `ADR-023` |
| `REG-03` | `a@ex.com` exists; handle `bob_2` unused | `{handle: "bob_2", email: "A@EX.COM", password}` | `202` (same as `REG-01`, no enumeration) | No new `users` or `email_tokens` row; email double: none sent | `ADR-023`, `SEC-003` |
| `REG-04` | Any | Non-ASCII/out-of-range handle, invalid email, or password `<10` / `>128` scalars | `400 invalid_request` | No DB writes; email double: none sent; error body echoes no input | `ADR-023`, `SEC-001`, `SEC-031` |

## 2. `POST /v1/auth/verify-email`

| Case ID | Precondition | Request | Status + Code | DB & Email Double Assertions | Rules |
|---|---|---|---|---|---|
| `VER-01` | Unverified user; unused `verify_email` token; `Clock < created_at + 24h` (`23h59m59s`) | `{token}` | `204` | `users.email_verified_at = now`; `email_tokens.used_at = now`; email double: none sent | `ADR-023`, `TST-003` |
| `VER-02` | Token already consumed (`used_at IS NOT NULL`) | `{token}` (same as `VER-01`) | `400 invalid_token` | `users.email_verified_at` & `email_tokens.used_at` unchanged; email double: none sent | `ADR-023` |
| `VER-03` | Unverified user; `Clock >= created_at + 24h` (`24h00m00s`) | `{token}` | `400 invalid_token` | `users.email_verified_at IS NULL`; `email_tokens.used_at IS NULL`; email double: none sent | `ADR-023`, `TST-003` |
| `VER-04` | Unknown token, `reset_password` token, or malformed JSON | `{token}` / bad JSON | `400 invalid_token` (or `400 invalid_request` on malformed JSON) | No DB writes; email double: none sent | `ADR-023`, `SEC-031` |

## 3. `POST /v1/auth/login`

| Case ID | Precondition | Request | Status + Code | DB & Email Double Assertions | Rules |
|---|---|---|---|---|---|
| `LOG-01` | Verified user, `<5` active devices (`revoked_at IS NULL`) | `{handle, password, device: {platform: "ios", name?}}` | `200` (`{access_token, refresh_token, user_id, device_id, session_id, access_expires_at}`) | `devices` row (`platform`, trimmed `name` or `NULL`); `sessions` row (`family_id`, SHA-256 `refresh_token_hash`, `expires_at=now+30d`, `rotated_at=NULL`, `revoked_at=NULL`); PASETO v4.public `sub`/`did`/`sid`/`exp(+15m)`/`iat` + `kid` footer; email double: none | `ADR-024`, `SEC-002`, `SEC-004`, `SEC-005`, `TST-003` |
| `LOG-02` | Handle does not exist | `{handle: "missing", password, device}` | `401 invalid_credentials` | No `devices` or `sessions` row inserted; email double: none sent | `SEC-003` |
| `LOG-03` | Existing handle (verified or unverified), wrong password | `{handle, password: "wrong...", device}` | `401 invalid_credentials` (uniform with `LOG-02`) | No `devices` or `sessions` row inserted; constant-time verify; email double: none | `SEC-002`, `SEC-003` |
| `LOG-04` | Unverified user (`email_verified_at IS NULL`), correct password | `{handle, password, device}` | `403 email_not_verified` | No `devices` or `sessions` row inserted; email double: none sent | `ADR-023` |
| `LOG-05` | Verified user has 5 active devices (`MAX_ACTIVE_DEVICES`, `revoked_at IS NULL`) | `{handle, password, device}` (6th device) | `409 device_limit` | Active `devices` count stays 5; no 6th `devices`/`sessions` row (revoking 1 device then unblocks login); email double: none | `PRO-023`, `SEC-013` |
| `LOG-06` | Verified user | Invalid `platform` (not `android`/`ios`) or invalid `device.name` | `400 invalid_request` | No DB writes; email double: none sent | `SEC-031` |

## 4. `POST /v1/auth/refresh`

| Case ID | Precondition | Request | Status + Code | DB & Email Double Assertions | Rules |
|---|---|---|---|---|---|
| `REF-01` | Active session (`rotated_at IS NULL`, `revoked_at IS NULL`, `Clock < expires_at` 30d), device active | `{refresh_token}` | `200` (rotated pair) | Old `sessions.rotated_at = now`; new `sessions` row with same `family_id`, same `device_id`, new SHA-256 `refresh_token_hash`, `expires_at=now+30d`; new PASETO access token (`+15m`); email double: none | `REL-015`, `SEC-004`, `SEC-005`, `SEC-006`, `TST-003` |
| `REF-02` | Prior `refresh_token` already rotated (`rotated_at IS NOT NULL`) | `{refresh_token}` (replayed token) | `401 token_reused` | **All** `sessions` sharing `family_id` (including active rotated child) get `revoked_at = now`; no new session created; email double: none | `REL-015`, `SEC-006`, `TST-019` |
| `REF-03` | Expired (`Clock >= expires_at` 30d), unknown, or revoked (`revoked_at IS NOT NULL`) token / revoked device | `{refresh_token}` | `401 unauthorized` | No new `sessions` row; existing `revoked_at` unchanged; email double: none | `SEC-005`, `SEC-011`, `TST-003` |

[ADR-081](../adr/ADR-081-retryable-session-refresh.md) excepts an eligible retry within five minutes while the linked successor is unused: return a replacement pair instead of `REF-02`. It retains strict replay handling for expired rotated tokens.

## 5. `POST /v1/auth/logout`

| Case ID | Precondition | Request | Status + Code | DB & Email Double Assertions | Rules |
|---|---|---|---|---|---|
| `LGO-01` | Valid Bearer access token for active session | `Authorization: Bearer <token>` | `204` | Current `sessions.revoked_at = now` (other sessions/devices untouched); control msg on `user:{id}` if connected; email double: none | `SEC-011`, `SEC-013` |
| `LGO-02` | Missing/malformed Bearer, bad signature, unknown `kid`, expired (`>=15m`), or revoked session | `Authorization: Bearer <bad>` / omitted | `401 unauthorized` | No `sessions` rows modified; email double: none sent | `SEC-004`, `SEC-007`, `SEC-011` |

## 6. `POST /v1/auth/password-reset/request`

| Case ID | Precondition | Request | Status + Code | DB & Email Double Assertions | Rules |
|---|---|---|---|---|---|
| `PRR-01` | Existing user with `email` (match on `lower(email)`) | `{email}` | `202` | `email_tokens` row (`purpose='reset_password'`, SHA-256 `token_hash`, `expires_at=now+1h`, `used_at IS NULL`); email double: 1 `reset_password` sent | `ADR-023`, `TST-003` |
| `PRR-02` | No user matches `lower(email)` | `{email: "nobody@ex.com"}` | `202` (identical to `PRR-01`, no enumeration) | No `email_tokens` row inserted; email double: none sent | `ADR-023`, `SEC-003` |

## 7. `POST /v1/auth/password-reset/confirm`

| Case ID | Precondition | Request | Status + Code | DB & Email Double Assertions | Rules |
|---|---|---|---|---|---|
| `PRC-01` | User has `>=2` active sessions; unused `reset_password` token; `Clock < created_at + 1h` (`59m59s`) | `{token, new_password}` (10..=128 scalars) | `204` | `users.password_hash` updated (Argon2id); `email_tokens.used_at = now`; **all** user `sessions.revoked_at = now`; old password fails `LOG-03`, new succeeds `LOG-01`; email double: none | `ADR-023`, `ADR-024`, `SEC-002`, `BE-030`, `TST-003` |
| `PRC-02` | `reset_password` token already used (`used_at IS NOT NULL`) | `{token, new_password}` | `400 invalid_token` | `users.password_hash` & `sessions` unchanged; email double: none | `ADR-023` |
| `PRC-03` | `reset_password` token expired (`Clock >= created_at + 1h`) | `{token, new_password}` | `400 invalid_token` | `users.password_hash`, `email_tokens.used_at`, & `sessions` unchanged; email double: none | `ADR-023`, `TST-003` |
| `PRC-04` | Unknown or `verify_email` token, OR invalid `new_password` (`<10` / `>128` scalars) | `{token, new_password}` | `400 invalid_token` (token) / `400 invalid_request` (password/JSON) | `users.password_hash` & `email_tokens.used_at` unchanged; email double: none | `ADR-023`, `SEC-031` |

## 8. `GET /v1/devices`

| Case ID | Precondition | Request | Status + Code | DB & Email Double Assertions | Rules |
|---|---|---|---|---|---|
| `DEV-01` | Valid Bearer token; caller owns `N` (`1..=5`) devices; another user also has devices | `Authorization: Bearer <token>` | `200` list | Read-only (no DB writes); returns only caller's devices (other user's devices excluded); email double: none | `SEC-013`, `TST-018` |
| `DEV-02` | Missing, invalid, expired, or revoked Bearer token | `Authorization: Bearer <bad>` / omitted | `401 unauthorized` | Read-only; no device data returned; email double: none | `SEC-004`, `SEC-011` |

## 9. `DELETE /v1/devices/{id}`

| Case ID | Precondition | Request | Status + Code | DB & Email Double Assertions | Rules |
|---|---|---|---|---|---|
| `DRVK-01` | Valid Bearer token; `{id}` is caller's active device with active session(s) | `DELETE /v1/devices/{id}` (Bearer) | `204` | Target `devices.revoked_at = now`; all active `sessions` for `device_id` get `revoked_at = now`; subsequent refresh/Bearer fail; active count decreases; email double: none | `SEC-011`, `SEC-013`, `TST-018`, `TST-019` |
| `DRVK-02` | Valid Bearer token; `{id}` belongs to **another** user OR does not exist | `DELETE /v1/devices/{other_id}` (Bearer) | `404 not_found` (never `403`: no existence leak) | Other user's `devices` and `sessions` untouched (`revoked_at` unchanged); email double: none | `SEC-013`, `TST-018` |
| `DRVK-03` | Missing/invalid/expired/revoked Bearer, OR non-UUID `{id}` | `DELETE /v1/devices/{id}` | `401 unauthorized` (auth) / `400 invalid_request` (UUID) | No DB writes; email double: none | `SEC-011`, `SEC-031` |

## 10. WebSocket Upgrade Auth & Lifecycle

| Case ID | Precondition | Request | Status / CloseCode | DB & Email Double Assertions | Rules |
|---|---|---|---|---|---|
| `WS-01` | Active session & device; valid PASETO signed with active or previous keyring `kid` | WS upgrade with `Authorization: Bearer <token>` | `101` Upgrade | Bound to `(sub, did, sid)`; previous `kid` accepted during rotation; email double: none | `REL-016`, `SEC-007`, `SEC-008`, `PRO-031` |
| `WS-02` | Any | Upgrade missing `Authorization`, token in query string (`?token=...`), bad signature, or unknown `kid` | `CloseCode::Unauthorized` (`4001`) | Connection rejected/closed `4001`; no live session registered; email double: none | `SEC-008`, `SEC-009`, `PRO-019`, `PRO-031` |
| `WS-03` | `Clock >= exp` (15m elapsed) | WS upgrade with expired `Authorization: Bearer <token>` | `CloseCode::Unauthorized` (`4001`) | Connection rejected/closed `4001`; email double: none | `SEC-004`, `PRO-019`, `PRO-031`, `TST-003` |
| `WS-04` | Session/device has `revoked_at IS NOT NULL`, OR live revocation occurs via `DRVK-01`/`LGO-01`/`PRC-01` | Upgrade with revoked session OR open WS receives `user:{id}` revocation control msg | Reject revoked upgrade; live closure attempts `CloseCode::SessionRevoked` (`4002`), best effort | On notification stop work immediately; assert `4002` delivery on a writable sink. Transport loss is also accepted within ADR-052's single 2-second deadline from the earliest close trigger/closing-set entry (normal scheduling latency excluded), including forced drop and registry/closing-set cleanup; reject revoked credentials afterward. Retain `<=15m` fallback with ADR-054's PostgreSQL current check starting 3 s before expiry, 1 s total including pool acquisition, stopping work/delivery on failure or timeout and leaving 2 s for ADR-052 closure; email double: none | `SEC-011`, `SEC-012`, `PRO-019`, `PRO-033`, `TST-019`, `ADR-052`, `ADR-054`, `ADR-055` |
| `WS-05` | Connected client (`WS-01`); virtual time approaches `exp` + `30s` grace | In-band `auth.refresh` with fresh token before `exp+30s` vs no refresh after `exp+30s` | On valid refresh, the connection stays open. If the current check fails or times out, stop work and delivery and close within ADR-052's deadline, regardless of grace. Otherwise, close an expired, unrefreshed connection with `CloseCode::Unauthorized` (`4001`) after the `30s` grace | Updated token validated on connection; the failed or timed-out check and the expired, unrefreshed connection each end as in the previous column; email double: none | `REL-016`, `SEC-010`, `PRO-032`, `TST-004`, `ADR-054` |
| `WS-06` | Two verified users (`A`, `B`) upgraded (`WS-01`) and refreshed (`WS-05`) | Client `A` sends message frame to `B` through `relay-server` | Message delivered to `B` | End-to-end WS auth + in-band refresh + message routing succeeds; email double: none | `REL-016`, `TST-016` |

## 11. Cross-Cutting Telemetry & Offline SQLx Verification

| Case ID | Precondition | Trigger | Expected Outcome | Assertions | Rules |
|---|---|---|---|---|---|
| `OBS-01` | Test `tracing` capture subscriber attached | Run `REG-01`, `REG-04`, `VER-01`, `LOG-01`, `LOG-03`, `REF-01`, `PRR-01`, `PRC-01`, `WS-01` | All flows complete | Captured logs/traces/metrics/error bodies contain zero passwords, emails, email tokens, access tokens, or refresh tokens (`REDACTED` Debug) | `SEC-001`, `TST-021` |
| `OBS-02` | Fresh PostgreSQL & `N-1` schema DBs | Apply `server/relay-server/migrations/` + `SQLX_OFFLINE=true` check | Exit 0 | Migrations apply cleanly on fresh & `N-1` DBs; `cargo sqlx prepare --check` / offline build passes | `REL-017`, `BE-035`, `TST-036`, `TST-037` |

## 12. REL-014..REL-017 Mapping & Test Level Split

- **`REL-014` (Q1 resolved in Accepted ADR):** `ADR-023` (Accepted) + `REG-01`..`04`, `VER-01`..`04`, `LOG-04`, `PRR-01`..`02`, `PRC-01`..`04`, `OBS-01`.
- **`REL-015` (Refresh rotation & reuse family revocation on real PostgreSQL):** `LOG-01`, `REF-01`..`03`, `LGO-01`, `DRVK-01`, `PRC-01`.
- **`REL-016` (Two authenticated WS clients + `auth.refresh` exchange a message):** `WS-01`..`06`.
- **`REL-017` (Migrations on fresh/`N-1` PostgreSQL + `SQLX_OFFLINE=true`):** `OBS-02` (+ DB schema constraints in `REG-*`, `VER-*`, `LOG-*`, `REF-*`, `PRR-*`, `PRC-*`, `DEV-*`, `DRVK-*`).

**Unit level (`#[cfg(test)]`, no containers, `TST-001`, `TST-008`):**
- Value-type parsing & `REDACTED` Debug (`Handle`, `Email`, `Password`, `Platform`, `DeviceName`) covering `REG-04`, `LOG-06`, `PRC-04`, `OBS-01`.
- Argon2id hash/constant-time verify (`LOG-01`..`03`, `PRC-01`), SHA-256 token hashing, PASETO v4.public + multi-`kid` keyring (`WS-01`..`03`), injected `Clock` expiry/grace boundary checks (`VER-01`..`03`, `PRC-01`..`03`, `REF-01`..`03`, `WS-05`), and `tracing` redaction layer unit test (`OBS-01`).

**Required Testcontainers integration level (`server/relay-server/tests/`, real PostgreSQL + Redis, `TST-009`; Redis implementation/tests outstanding):**

Redis tests must use ADR-055's exact image digest (see `10_testing_quality.md`, TST rules) and cover ADR-054 connection/command stalls, full-jitter reconnect, recovery batch pacing and pool-inclusive timeout, subscription limits, the >5,000 retained-zero-count-user epoch reset, and pre-expiry fail-closed enforcement. These are target tests, not existing evidence.

- Full Axum HTTP router + real PostgreSQL for `REG-01`..`04`, `VER-01`..`04`, `LOG-01`..`06`, `REF-01`..`03`, `LGO-01`..`02`, `PRR-01`..`02`, `PRC-01`..`04`, `DEV-01`..`02`, `DRVK-01`..`03` (verifying real unique indexes, `CHECK` constraints, `family_id` revocation, `MAX_ACTIVE_DEVICES`, and `EmailSender` double).
- Real PostgreSQL + Redis for `WS-01`..`06` (WS upgrade, `auth.refresh`, `user:{id}` revocation `4002`, two-client exchange), `OBS-01` end-to-end log capture, and `OBS-02` fresh/`N-1` migration + `SQLX_OFFLINE=true`.

## 13. Open Questions (not specified in `CONTEXT.md`)

1. **WS upgrade route & auth rejection mechanism:** `CONTEXT.md` §6 omits the WS upgrade URL path (e.g. `/v1/ws`), whether browser WS tickets (`SEC-008`, `PRO-031`) are deferred beyond G2, and whether failed upgrade auth responds HTTP `401 unauthorized` pre-upgrade vs `101` followed by a WS close frame (`4001`/`4002`).
2. **Response JSON schemas for `/v1/auth/refresh` and `/v1/devices`:** `CONTEXT.md` §6 specifies "rotated pair" for `/v1/auth/refresh` and "200 list" for `GET /v1/devices`, without naming exact fields or whether revoked devices are filtered out of `GET /v1/devices`.
3. **Invalid/expired refresh token error code:** `CONTEXT.md` §6 specifies `401 token_reused` for rotated-token replay; §8 provides `401 unauthorized` vs `401 invalid_credentials` without explicitly assigning which covers unknown, expired, or revoked refresh tokens (`REF-03` assumes `401 unauthorized`).
4. **Deleted user (`users.deleted_at IS NOT NULL`) auth outcome:** `CONTEXT.md` §5 includes `deleted_at` and `TST-018` requires deleted-user authorization tests, but §6 does not specify whether login/refresh/WS for a deleted user return `401 invalid_credentials` / `401 unauthorized`.
5. **Malformed email syntax on `POST /v1/auth/password-reset/request`:** `CONTEXT.md` §6 says `→ 202 always`, while §8 defines `400 invalid_request` for invalid fields; clarify whether malformed email returns `400 invalid_request` or `202`.
6. **Minimal message exchange contract for `REL-016` at G2:** `CONTEXT.md` §6 covers auth/devices only while `REL-016` requires two authenticated WS clients to exchange a message before G3 (`WS-06`).
