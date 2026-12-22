# G2 Auth Threat Model

> Handle reservation, pending-login outcomes, verification/password promotion, reset ordering and rollout assumptions: **changes with ADR-050/051 at the cutover**; implementation PRs will rewrite the affected parts.

Lane H · task T2 (`IDEA/DOC`) · branch `g2/t2` · `≤ 200` lines.
Sources: `g2/CONTEXT.md` (§2, §5, §6, §8), `ADR-017`, `ADR-022`, `ADR-023`, `ADR-024`, `09_security_privacy.md` (`SEC-*`), `04_backend.md` (`BE-030/035/036`), `11_operations.md` (`OPS-024/031/038`), `12_release_gates.md` (`REL-014..017/023..025`), `02_architecture.md` (`ARC-*`).
Scope: HTTP auth, identity, sessions, devices, email flows, and observability in `server/relay-server`. Gaps below are marked **Proposed** for the owner (not decided here).

## 1. Trust Boundaries & Assumptions

- Untrusted clients over public networks terminate TLS before `relay-server` (`SEC-023`; plaintext loopback allowed only in local dev/test).
- PostgreSQL and SMTP servers are trusted internal/configured services; `EmailSender` (`lettre`) and SQLx repos sit behind ports (`ARC-012`, `ARC-022/024`).
- Redis-backed live WebSocket revocation (`4002`, `SEC-011`, `REL-024`) lands with WS work; wave-2 HTTP revokes DB sessions immediately.

## 2. STRIDE Analysis by Asset

### 2.1 Passwords (`Password` input, `users.password_hash`)
| STRIDE | Threat | Status: Decided Mitigation or Gap (**Proposed** for owner) |
|---|---|---|
| **S** | Account enumeration / brute force via login | **Decided:** Uniform `401 invalid_credentials` (`CONTEXT §6`, `SEC-003`). **Gap — Proposed:** dummy Argon2id verify on unknown handle for constant timing (`SEC-003`); apply `SEC-018` (`10/15m` per `(handle,IP)`) before G4 or accept G4 deferral (`REL-023`). |
| **T** | Unauthorized password overwrite | **Decided:** Reset confirm requires single-use 32B SHA-256 token and revokes all user sessions (`ADR-023`, `CONTEXT §6`). |
| **R** | Disputed password change/login | **Gap — Proposed:** emit non-PII security audit log (`user_id`, outcome) on login/reset. |
| **I** | Cracking or plaintext leakage | **Decided:** Argon2id (`m=19456`, `t=2`, `p=1`) (`ADR-024`, `SEC-002`); `Password` has `REDACTED` `Debug`, no `Display`, `expose()` only, never echoed (`CONTEXT §8`, `SEC-001`); TLS (`SEC-023`) & encrypted disks/backups (`SEC-025`). **Gap — Proposed:** constant-time comparison helper where digests/secrets are compared in Rust (`SEC-003`); target-hardware 100–250 ms tuning benchmark (`SEC-002`, `ADR-024`). |
| **D** | Async runtime stall / CPU exhaustion | **Decided:** 10–128 scalar length bound (`CONTEXT §2/§8`); Argon2id runs in `spawn_blocking` (`ADR-024`, `SEC-002`, `BE-030`). **Gap — Proposed:** bound `spawn_blocking` Argon2id concurrency (semaphore) to cap RAM/CPU under burst. |
| **E** | Login before email verification | **Decided:** Unverified account rejected with `403 email_not_verified` (`CONTEXT §6`, `ADR-023`). |

### 2.2 Access Tokens (PASETO v4.public Ed25519 keys + `kid` rotation)
| STRIDE | Threat | Status: Decided Mitigation or Gap (**Proposed** for owner) |
|---|---|---|
| **S** | Forged or replayed token | **Decided:** Ed25519 signature via `pasetors`, 15-min `exp`, `iat`, `sub`/`did`/`sid`, `kid` footer (`ADR-024`, `SEC-004`, `SEC-007`). **Gap — Proposed:** specify `iat`/clock-skew leeway (e.g., `≤ 30 s`). |
| **T** | Algorithm confusion / claim tampering | **Decided:** PASETO v4.public prevents JWT `alg=none` and key-confusion by design (`ADR-024`, `SEC-039`). |
| **R** | Unattributed API actions | **Decided:** Verified claims bind every request to `sub` (`user_id`), `did` (`device_id`), `sid` (`session_id`) (`SEC-004`). |
| **I** | Token or signing-key theft | **Decided:** Engine memory only on mobile (`SEC-028`), WS `Authorization: Bearer` header (never query string, `SEC-008/009`, `ADR-017`), TLS (`SEC-023`), redacted logs (`SEC-001`), no repo/binary secrets (`SEC-032`). **Gap — Proposed:** define keyring env/KMS config format and `docs/runbooks/` rotation + emergency key-revocation runbook (`SEC-007`, `OPS-038`). |
| **D** | Outage during key rotation or expiry | **Decided:** Multi-`kid` verifier keyring (active + previous) (`ADR-024`, `SEC-007`); in-band WS refresh avoids reconnect storms (`ADR-017`, `SEC-010`). |
| **E** | Revoked session still accepted | **Decided:** `SEC-012` / `ADR-017` accept up to 15-min WS delay when Redis is down. **Gap — Proposed:** decide if HTTP Bearer middleware queries `sessions.revoked_at` / `users.deleted_at` or relies on 15-min stateless TTL. |

### 2.3 Refresh-Token Families (`sessions.refresh_token_hash`, `family_id`)
| STRIDE | Threat | Status: Decided Mitigation or Gap (**Proposed** for owner) |
|---|---|---|
| **S** | Guessing or stealing client token | **Decided:** 32 random bytes base64url, opaque, 30-day TTL (`ADR-024`, `SEC-005`), Keychain/Keystore on mobile (`SEC-027`). |
| **T** | Concurrent-refresh race / hash mismatch | **Gap — Proposed:** atomic `UPDATE ... WHERE refresh_token_hash = $1 AND rotated_at IS NULL AND revoked_at IS NULL AND expires_at > now()` in one transaction; confirm constant-time comparison for any Rust-side digest check (`SEC-003`). |
| **R** | Silent replay of rotated token | **Decided:** Reuse returns `401 token_reused` and revokes entire `family_id` (`CONTEXT §6`, `SEC-006`, `ADR-017`, `REL-015`). |
| **I** | DB dump exposes refresh tokens | **Decided:** Stored only as SHA-256 hash (`sessions.refresh_token_hash` UNIQUE, `ADR-024`, `SEC-005`); redacted from logs (`SEC-001`). |
| **D** | Unbounded `sessions` table growth | **Decided:** 30-day retention target in `OPS-031` (G7). **Gap — Proposed:** schedule batched cleanup job before G7 (`OPS-032`). |
| **E** | Stolen token survives logout/reset/revoke | **Decided:** Logout, `DELETE /v1/devices/{id}`, and `password-reset/confirm` revoke sessions (`CONTEXT §6`, `ADR-023`, `SEC-013`). |

### 2.4 Email Tokens (`email_tokens`: `verify_email`, `reset_password`)
| STRIDE | Threat | Status: Decided Mitigation or Gap (**Proposed** for owner) |
|---|---|---|
| **S** | Guessing or replaying link token | **Decided:** 32 random bytes base64url, SHA-256 `token_hash` UNIQUE, single-use (`used_at`), TTL 24 h verify / 1 h reset (`ADR-023`, `CONTEXT §2/§5`). |
| **T** | Cross-purpose or concurrent double-use | **Decided:** `purpose` CHECK (`'verify_email' \| 'reset_password'`) (`CONTEXT §5`). **Gap — Proposed:** atomic `UPDATE ... WHERE used_at IS NULL AND expires_at > now() AND purpose = $2` so concurrent submits cannot race. |
| **R** | Unverified state or reset traceability | **Decided:** `created_at` and `used_at` stored (`CONTEXT §5`); reset revokes all sessions (`ADR-023`). |
| **I** | Email enumeration or URL token leak | **Decided:** Duplicate register & reset request always return `202`; bad token returns `400 invalid_token` (`CONTEXT §6`, `ADR-023`). **Gap — Proposed:** equalize `202` latency (async dispatch) so skipped sends don't leak existence; require POST-only token submission (no GET query tokens, `SEC-009` principle). |
| **D** | Email bombing / SMTP quota exhaustion | **Gap — Proposed:** per-IP and per-email rate limits on reset requests and verify resends (`SEC-019` `5/h/IP` is G4 `REL-023`); decide whether a new token invalidates prior unused tokens of the same `(user_id, purpose)`. |
| **E** | Resetting another user / bypassing verify | **Decided:** Token bound to `user_id` + `purpose`; login requires `email_verified_at` (`ADR-023`, `CONTEXT §6`). |

### 2.5 Device & Session Records (`users`, `devices`, `sessions`)
| STRIDE | Threat | Status: Decided Mitigation or Gap (**Proposed** for owner) |
|---|---|---|
| **S** | Malformed handle/email/platform/name | **Decided:** Parse-don't-validate domain types (`Handle`, `Email`, `Platform`, trimmed 1..=64 name; `CONTEXT §8`). |
| **T** | SQL injection or cross-module corruption | **Decided:** Parameterized SQLx compile-time checked queries (`SEC-030`, `BE-035/036`, `REL-017`); owner-port writes only (`ARC-022/024`, `CONTEXT §8`). |
| **R** | Tampered client timestamps | **Decided:** Authoritative server `timestamptz` (`created_at`, `last_seen_at`, `revoked_at`, `deleted_at`; `CONTEXT §5`). |
| **I** | Cross-user email or device-ID disclosure | **Decided:** Email never shown to other users (`ADR-023`); `Email` `REDACTED` `Debug`, no `Display` (`CONTEXT §8`). **Gap — Proposed:** return `404 not_found` (not `403`) on `DELETE /v1/devices/{id}` for non-owned IDs to avoid enumeration. |
| **D** | Device proliferation bypassing cap | **Decided:** Max 5 active devices (`MAX_ACTIVE_DEVICES`, `409 device_limit`, `SEC-021`, `CONTEXT §6/§8`). **Gap — Proposed:** lock user row or serialize check+insert in login tx so concurrent logins cannot exceed 5. |
| **E** | Deleted user or revoked device access | **Decided:** `DELETE /v1/devices/{id}` scoped to caller (`CONTEXT §6`). **Gap — Proposed:** require `deleted_at IS NULL` in auth/user lookups (`SEC-037`); live WS `4002` kick (`SEC-011`, `REL-024`) lands with WS phase. |

### 2.6 SMTP Credentials (`EmailSender` + `lettre`)
| STRIDE | Threat | Status: Decided Mitigation or Gap (**Proposed** for owner) |
|---|---|---|
| **S/I** | Credential leak or plaintext SMTP | **Decided:** Secrets out of VCS (`SEC-032`), validated at startup (`SEC-033`, `OPS-024`), `tokio1-rustls-tls` (`CONTEXT §3`, `SEC-023`), `500 internal` hides cause (`CONTEXT §8`). **Gap — Proposed:** reject unauthenticated/plaintext SMTP outside explicit local dev mode (`Mailpit`); select/verify prod SMTP before G7 (`ADR-023`). |
| **T** | Email header / CRLF injection | **Gap — Proposed:** enforce `lettre::message::Mailbox` parsing and reject CR/LF in email/display inputs. |
| **D** | Slow SMTP blocks HTTP threads | **Gap — Proposed:** bound SMTP timeouts and dispatch via bounded queue/worker (`BE-032`). |
| **R/E** | Auth module accesses SMTP directly | **Decided:** `EmailSender` port isolates transport in `infrastructure/email/` (`ARC-012/019`, `ADR-024`). |

### 2.7 Logs (`tracing` & metrics)
| STRIDE | Threat | Status: Decided Mitigation or Gap (**Proposed** for owner) |
|---|---|---|
| **I** | PII, token, or key leak in telemetry | **Decided:** `SEC-001` bans bodies/tokens/keys; `Email`/`Password` `REDACTED` `Debug`, no `Display`; fixed HTTP error strings (`CONTEXT §8`, `WF-015`). **Gap — Proposed:** enforce `SEC-001` redaction tests before G4 (`REL-025`), scrub `Authorization` headers in HTTP trace layers, and map serde deserialization failures to fixed `invalid_request` without echoing input. |
| **T** | Log forging via control chars | **Gap — Proposed:** use structured `tracing` fields and strip/reject control chars on validated inputs. |
| **R** | Missing forensic trail for auth abuse | **Gap — Proposed:** standardize non-PII auth audit fields (`user_id`, `device_id`, `session_id`, `family_id`, outcome) for login, reuse, reset, and revocation. |

## 3. Summary of Proposed Items for Owner Decision

1. Dummy Argon2id verify on unknown-handle login (`SEC-003`) + `spawn_blocking` concurrency semaphore.
2. Whether basic login/reset/verify rate limits (`SEC-018/019`) land in G2 or stay at G4 (`REL-023`), plus invalidation policy for superseded email tokens and async `202` email dispatch.
3. Constant-time hash comparison helper (`SEC-003`) and atomic `UPDATE` guards for refresh rotation and email-token redemption.
4. PASETO `kid` keyring config schema, clock-skew leeway, HTTP `sessions.revoked_at` DB-check policy, and `docs/runbooks/` rotation runbook (`SEC-007`, `OPS-038`).
5. `deleted_at IS NULL` check across auth queries, per-user lock on `MAX_ACTIVE_DEVICES`, `404` on non-owned `DELETE /v1/devices/{id}`, and `Authorization`/serde redaction tests in wave 2.
6. Non-dev SMTP TLS/auth startup guard, `Mailbox` CRLF rejection, bounded SMTP timeouts, and non-PII auth audit log schema.

## 4. Review Checklist for Wave-2 PRs

- [ ] Only §3 workspace crates/versions used; no `unwrap`/`expect`/`panic` outside tests (`CONTEXT §3, §4, §7`).
- [ ] Passwords hashed/verified with Argon2id inside `tokio::task::spawn_blocking` (`SEC-002`, `BE-030`, `ADR-024`).
- [ ] Login returns uniform `401 invalid_credentials` for unknown handle and wrong password; check dummy-hash timing policy (`SEC-003`).
- [ ] `Email` and `Password` keep `REDACTED` `Debug`, no `Display`, and parse/validation errors never echo input (`CONTEXT §8`, `SEC-001`).
- [ ] Fixed HTTP error `code`/`message` strings only; `500 internal` never exposes DB/SMTP/crypto causes (`CONTEXT §8`).
- [ ] Access tokens use PASETO v4.public Ed25519 with 15-min `exp`, `sub`/`did`/`sid`/`iat`, `kid` footer, and multi-`kid` keyring (`SEC-004`, `SEC-007`, `ADR-024`).
- [ ] Refresh & email tokens are 32 random bytes base64url, stored only as SHA-256 hashes, and consumed atomically (`SEC-005`, `ADR-023/024`).
- [ ] Refresh reuse returns `401 token_reused` and revokes the full `family_id` (`SEC-006`, `ADR-017`, `REL-015`).
- [ ] `register` (duplicate email) and `password-reset/request` always return `202`; `verify-email` / `reset-password` reject wrong `purpose` or expired/used tokens (`ADR-023`, `CONTEXT §6`).
- [ ] `password-reset/confirm` and `DELETE /v1/devices/{id}` revoke matching sessions; `DELETE /v1/devices/{id}` enforces ownership (`ADR-023`, `SEC-013`).
- [ ] Active devices capped at `MAX_ACTIVE_DEVICES` (`5`, `409 device_limit`) and `deleted_at` tombstones cannot log in (`SEC-021`, `SEC-037`).
- [ ] All queries parameterized/checked via SQLx with `.sqlx/` committed, and cross-module writes go only through owning ports (`SEC-030`, `BE-035`, `ARC-024`).
- [ ] No tokens, emails, passwords, or keys appear in `tracing` logs, metrics, or HTTP span headers (`SEC-001`, `WF-015`).
