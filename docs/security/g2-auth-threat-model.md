# G2 Auth Threat Model

> ADR-050/051 are implemented. A server built before them stays exposed until the [cutover](../runbooks/auth-cutover-adr-050-051.md) is done.
> ADR-054/055 are the target for Redis revocation. Redis is not used by code yet; cross-instance revocation and timing evidence remain outstanding.

Lane H · task T2 (`IDEA/DOC`) · branch `g2/t2` · `≤ 200` lines.
Sources: `g2/CONTEXT.md` (§2, §5, §6, §8), `ADR-017`, `ADR-022`, `ADR-023`/`ADR-031` (partially superseded by `ADR-050`/`ADR-051`), `ADR-024`, `ADR-047` (login delays), `ADR-050`/`ADR-051` (target authentication), `ADR-052` (closure), `ADR-054` (revocation bounds), `ADR-055` (Redis client/image), `09_security_privacy.md` (`SEC-*`), `04_backend.md` (`BE-030/035/036`), `11_operations.md` (`OPS-024/031/038`), `12_release_gates.md` (`REL-014..017/023..025`), `02_architecture.md` (`ARC-*`).
Scope: HTTP auth, identity, sessions, devices, email flows, and observability in `server/relay-server`. Gaps below are marked **Proposed** for the owner (not decided here).

## 1. Trust Boundaries & Assumptions

- Untrusted clients over public networks terminate TLS before `relay-server` (`SEC-023`; plaintext loopback allowed only in local dev/test).
- PostgreSQL and SMTP servers are trusted internal/configured services; `EmailSender` (`lettre`) and SQLx repos sit behind ports (`ARC-012`, `ARC-022/024`).
- Redis-backed live WebSocket revocation (`4002`, `SEC-011`, `REL-024`) is required but unimplemented. PostgreSQL remains authoritative; ADR-054 bounds recovery and pre-expiry checks. ADR-055 selects a client without TLS features, so decide and enable Redis TLS before deployment; plaintext is limited to loopback local development/test harnesses (`SEC-023`).

## 2. STRIDE Analysis by Asset

### 2.1 Passwords (`Password` input, `users.password_hash`)
| STRIDE | Threat | Status: Decided Mitigation or Gap (**Proposed** for owner) |
|---|---|---|
| **S** | Account enumeration / brute force via login | **Decided:** Uniform `401 invalid_credentials` (`CONTEXT §6`, `SEC-003`). **Decided:** select only verified/nondeleted credentials; pending/absent handles use one dummy verification and the same failure-delay/rate-limit path (`ADR-050`, `SEC-018`, `ADR-047`). |
| **T** | Unauthorized password overwrite | **Decided:** Verify requires `{email,code,new_password,handle?}`; validate syntax and 10–128 Unicode-scalar password policy before account access, prove the code before password hashing/handle claim, then atomically replace the provisional hash, claim the handle, verify, consume proof, invalidate every other unused verification/reset code and revoke devices then sessions (`ADR-050/051`). Reset also hashes only after live proof, consumes its code and replaces the hash/revokes devices and sessions atomically, but never verifies or claims a handle. |
| **R** | Disputed password change/login | **Gap — Proposed:** emit non-PII security audit log (`user_id`, outcome) on login/reset. |
| **I** | Cracking or plaintext leakage | **Decided:** Argon2id (`m=19456`, `t=2`, `p=1`) (`ADR-024`, `SEC-002`); `Password` has `REDACTED` `Debug`, no `Display`, `expose()` only, never echoed (`CONTEXT §8`, `SEC-001`); TLS (`SEC-023`) & encrypted disks/backups (`SEC-025`). **Gap — Proposed:** constant-time comparison helper where digests/secrets are compared in Rust (`SEC-003`); target-hardware 100–250 ms tuning benchmark (`SEC-002`, `ADR-024`). |
| **D** | Async runtime stall / CPU exhaustion | **Decided:** 10–128 scalar length bound (`CONTEXT §2/§8`); Argon2id runs in `spawn_blocking` (`ADR-024`, `SEC-002`, `BE-030`). **Decided:** retain the bounded Argon2id pool (`ADR-050/051`). |
| **E** | Login before email verification | **Decided:** Pending-only/absent handles return uniform `401 invalid_credentials`, never `email_not_verified`; login selects only verified/nondeleted users and rechecks the password hash under the user lock (`ADR-050/051`). |

### 2.2 Access Tokens (PASETO v4.public Ed25519 keys + `kid` rotation)
| STRIDE | Threat | Status: Decided Mitigation or Gap (**Proposed** for owner) |
|---|---|---|
| **S** | Forged or replayed token | **Decided:** Ed25519 signature via `pasetors`, 15-min `exp`, `iat`, `sub`/`did`/`sid`, `kid` footer (`ADR-024`, `SEC-004`, `SEC-007`). **Gap — Proposed:** specify `iat`/clock-skew leeway (e.g., `≤ 30 s`). |
| **T** | Algorithm confusion / claim tampering | **Decided:** PASETO v4.public prevents JWT `alg=none` and key-confusion by design (`ADR-024`, `SEC-039`). |
| **R** | Unattributed API actions | **Decided:** Verified claims bind every request to `sub` (`user_id`), `did` (`device_id`), `sid` (`session_id`) (`SEC-004`). |
| **I** | Token or signing-key theft | **Decided:** Engine memory only on mobile (`SEC-028`), WS `Authorization: Bearer` header (never query string, `SEC-008/009`, `ADR-017`), TLS (`SEC-023`), redacted logs (`SEC-001`), no repo/binary secrets (`SEC-032`). **Gap — Proposed:** define keyring env/KMS config format and `docs/runbooks/` rotation + emergency key-revocation runbook (`SEC-007`, `OPS-038`). |
| **D** | Outage during key rotation or expiry | **Decided:** Multi-`kid` verifier keyring (active + previous) (`ADR-024`, `SEC-007`); in-band WS refresh avoids reconnect storms (`ADR-017`, `SEC-010`). |
| **E** | Revoked session still accepted | **Decided:** `SEC-012` / `ADR-054` retain the at-most-15-minute fallback, with a PostgreSQL current check starting 3 s before expiry and a 1 s total timeout including pool acquisition. Failure or timeout stops work and delivery, leaving 2 s for ADR-052 closure; the refresh grace cannot extend this. **Gap — Proposed:** decide if HTTP Bearer middleware queries `sessions.revoked_at` / `users.deleted_at` or relies on 15-min stateless TTL. |

### 2.3 Refresh-Token Families (`sessions.refresh_token_hash`, `family_id`)
| STRIDE | Threat | Status: Decided Mitigation or Gap (**Proposed** for owner) |
|---|---|---|
| **S** | Guessing or stealing client token | **Decided:** 32 random bytes base64url, opaque, 30-day TTL (`ADR-024`, `SEC-005`), Keychain/Keystore on mobile (`SEC-027`). |
| **T** | Concurrent-refresh race / hash mismatch | **Gap — Proposed:** atomic `UPDATE ... WHERE refresh_token_hash = $1 AND rotated_at IS NULL AND revoked_at IS NULL AND expires_at > now()` in one transaction; confirm constant-time comparison for any Rust-side digest check (`SEC-003`). ADR-081 locks the device first, then the predecessor and linked successor; re-read the link, eligibility and time after locking. First use locks device then successor and rechecks validity before authorization. |
| **R** | Silent replay of rotated token | **Decided:** Reuse returns `401 token_reused` and revokes entire `family_id` (`CONTEXT §6`, `SEC-006`, `ADR-017`, `REL-015`). ADR-081 excepts an eligible retry within five minutes while the linked successor is unused. |
| **I** | DB dump exposes refresh tokens | **Decided:** Stored only as SHA-256 hash (`sessions.refresh_token_hash` UNIQUE, `ADR-024`, `SEC-005`); redacted from logs (`SEC-001`). |
| **D** | Unbounded `sessions` table growth | **Decided:** 30-day retention target in `OPS-031` (G7). **Gap — Proposed:** schedule batched cleanup job before G7 (`OPS-032`). |
| **E** | Stolen token survives logout/reset/revoke | **Decided:** Logout, `DELETE /v1/devices/{id}`, and `password-reset/confirm` revoke sessions (`CONTEXT §6`, `ADR-023`, `SEC-013`). |

### 2.4 Email Codes (`email_codes`: `verify_email`, `reset_password`)
| STRIDE | Threat | Status: Decided Mitigation or Gap (**Proposed** for owner) |
|---|---|---|
| **S** | Guessing or replaying proof | **Decided:** Six-digit OS-CSPRNG codes, Argon2id hashes, 30-minute verification / 15-minute reset expiry, newest-only per purpose; five wrong guesses burn the code. For syntax/policy-valid requests, missing/ineligible code candidates or wrong/expired/used/burned proof return uniform `400 invalid_code` with exactly one real/dummy code check; no password hash or occupancy feedback before proof (`ADR-031/050/051`). |
| **T** | Cross-purpose, double-use or claim races | **Decided:** Lock user → newest eligible code; keep both locks through completion, never lock an incumbent/second pending user. Commit wrong attempts before any savepoint. Recheck expiry after lock waits, code work, password hashing/index waits and immediately before commit; expiry rolls back promotion. Only the verified/nondeleted handle index's violation yields post-proof `409 handle_taken`, with pending handle/hash/verification/revocation unchanged and proof retaining its original expiry/attempt budget; other failures remain errors (`ADR-050/051`). |
| **R** | Unverified state or reset ordering | **Decided:** Atomic promotion above; reset before verify changes only the provisional hash, while verify invalidates every unused pre-promotion reset code. A delayed reset cannot overwrite the mailbox holder's final choice (`ADR-051`). |
| **I** | Email enumeration or proof leakage | **Decided:** After validation/IP admission, check verified/nondeleted handle occupancy before any email branch: occupied → identical `409 handle_taken`, no mail/mutation; otherwise new email → pending row/code and `202`, existing email → unchanged/no mail and `202`, with equal off-worker password-plus-code hashing. Pending rows do not reserve handles; public lookup is verified/nondeleted only. Resend/reset-request return uniform `202` after admission. No links, conflict emails, availability route or proof token (`ADR-031/050/051`). |
| **D** | Email bombing / SMTP quota exhaustion | **Decided:** 60 s spacing and five codes/rolling hour/user/purpose; new issuance burns older unused codes of that purpose. Resend is pending/nondeleted only; reset is eligible for pending and verified nondeleted users. These limits are independent of G4 IP limits; admitted registration counts duplicates/conflicts before branching (`ADR-031/050/051`, `SEC-019`). |
| **E** | Activating an attacker's provisional password | **Decided:** Every pending promotion requires the mailbox holder's explicitly entered `new_password`, never registration/reset/storage fallback. Both mobile code screens start blank; completion/paste moves focus without submitting. Signup clears its registration password after `202`, always sends its selected handle and may auto-login only with that handle and the successfully submitted password; standalone verify returns to sign-in. On `409`, keep email/code/new password only in screen memory for retry; cancellation/disposal clears secrets. CLI rereads stdin each invocation (`ADR-051`). |

### 2.4.1 Closed: account takeover through a provisional password (PH-1)

**Threat:** someone registers another person's unused email with a password of their own; the mailbox holder enters the emailed code; the stranger then signs in.

**Status: closed in code (`ADR-051`); open on any server built before it.** Verification requires `new_password` from the mailbox holder and replaces the stored hash in the same transaction that claims the handle, so the registration password never signs in. A reset of a pending account changes only the provisional hash. Evidence: `scripts/cutover-rehearsal.py` (old server: chosen password rejected and provisional accepted; new server: the reverse, and a request without a password gets `invalid_request`) and the server tests of `verify_email`. Not covered: a stolen mailbox or code, phishing, and accounts already verified before the cutover.

**Open — account state is visible through response time (`SEC-003`).** Response time can show whether an address has an account and, on some operations, whether it is pending or verified. Measured with `scripts/auth-timing.py --baseline 13f7744 --runs 2` (release servers on the development Mac, sequential requests over loopback, 100 per cell, median gap from an unknown address, mean of two runs; revisions `13f7744` and `a4b154c`):

| operation | account state | `13f7744` ms | `a4b154c` ms |
|---|---|---|---|
| resend | pending | 7.0 | 8.0 |
| wrong-code verify | pending | 5.7 | 6.6 |
| wrong-code verify | verified | 2.3 | 2.6 |
| reset request | pending / verified | 5.8 / 6.2 | 5.7 / 6.3 |
| wrong-code reset | pending / verified | 5.6 / 6.1 | 5.2 / 5.3 |
| registration (registered address is faster) | pending / verified / deleted | -4.6 / -4.9 / -4.8 | -5.3 / -5.2 / -5.3 |

Login showed no gap, and apart from registration a deleted account looked like an unknown one. The gaps exist at `13f7744`; resend and wrong-code verify for a pending account measured about 1 ms larger at `a4b154c`, which is close to the spread between runs. Equal Argon2 work does not cover the database writes. No delay was added to hide it. It must be fixed and re-measured before the server is opened to the public or external testers ([runbook](../runbooks/auth-cutover-adr-050-051.md#5-record-and-reopen)).

After these measurements, the server was changed so that a wrong code for an already verified account does the same work as for an unknown address, and registration of a taken address commits its transaction like a new registration. Later runs with a different measuring setup observed a median difference of at most 0.07 ms for the verified account and about 4 ms for registration. That setup can itself introduce a bias between account states and was not equal to the one behind the table, so these runs do not show that a gap is gone; the other gaps remain and the runbook's prerequisite stays open.

### 2.4.2 Cutover boundary (`ADR-050/051`)

Close live auth admission and drain auth/email tasks before installing client C; keep auth unavailable until the combined server/schema cutover and both installed clients are smoke-tested. Record installed builds/revisions and confirm only the owner's phone and used Mac executables exist. Old-server `204` can silently retain the provisional password: test that only in isolation, never use a production fallback or retry without `new_password`. Missing evidence/additional installations postpones reopening; repair forward with auth unavailable, never roll back to the old server or restore global handle uniqueness. Preserve pending IDs, hashes and code state during migration; replace the hash only on successful promotion, with no grandfathering or proof renewal.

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

1. Target-hardware Argon2id calibration (`SEC-002`); retain the existing bounded hashing pool and off-worker execution required by ADR-050/051.
2. Email abuse controls beyond ADR-031 per-user/purpose budgets and the retained G4 IP limits require an owner decision; existing limits and code invalidation are decided, not optional.
3. Review constant-time secret comparisons (`SEC-003`) and atomic refresh rotation; email-code transaction ordering is decided by ADR-031/050/051.
4. PASETO `kid` keyring config schema, clock-skew leeway, HTTP `sessions.revoked_at` DB-check policy, and `docs/runbooks/` rotation runbook (`SEC-007`, `OPS-038`).
5. Per-user lock on `MAX_ACTIVE_DEVICES`, `404` on non-owned `DELETE /v1/devices/{id}`, and `Authorization`/serde redaction review; nondeleted-only login/lookup is already required by ADR-050/051.
6. Non-dev SMTP TLS/auth startup guard, `Mailbox` CRLF rejection, bounded SMTP timeouts, and non-PII auth audit log schema.

## 4. Implementation Review Checklist (evidence outstanding)

- [ ] Only §3 workspace crates/versions used; no `unwrap`/`expect`/`panic` outside tests (`CONTEXT §3, §4, §7`).
- [ ] Passwords hashed/verified with Argon2id inside `tokio::task::spawn_blocking` (`SEC-002`, `BE-030`, `ADR-024`).
- [ ] Login/lookup use only verified/nondeleted users; pending/absent login follows identical dummy-work, delay and rate-limit accounting (`SEC-003`, `ADR-050`).
- [ ] `Email` and `Password` keep `REDACTED` `Debug`, no `Display`, and parse/validation errors never echo input (`CONTEXT §8`, `SEC-001`).
- [ ] Fixed HTTP error `code`/`message` strings only; `500 internal` never exposes DB/SMTP/crypto causes (`CONTEXT §8`).
- [ ] Access tokens use PASETO v4.public Ed25519 with 15-min `exp`, `sub`/`did`/`sid`/`iat`, `kid` footer, and multi-`kid` keyring (`SEC-004`, `SEC-007`, `ADR-024`).
- [ ] Refresh tokens remain 32 random bytes/base64url stored as SHA-256; email codes use six digits/Argon2id, 30/15-minute lifetimes, newest-only and five wrong attempts (`SEC-005`, `ADR-024/031`).
- [ ] Refresh reuse returns `401 token_reused` and revokes the full `family_id` (`SEC-006`, `ADR-017`, `REL-015`); ADR-081 excepts eligible retries.
- [ ] Registration checks handle occupancy before email branching, counts all admitted attempts, and does equal hash work on free-handle new/duplicate email paths; verify validates policy before account access, proof before hash/claim, commits wrong attempts and preserves proof budgets on post-proof `409` (`ADR-050/051`).
- [ ] Verify atomically replaces the password, claims/verifies/consumes, invalidates every other unused verification/reset code and revokes devices/sessions; expiry/fault rollback and reset/verify ordering are tested (`ADR-051`).
- [ ] Both code screens require explicit blank password choice/submission, handle retry and generic recovery; standalone success and account-independent reset copy match ADR-051. CLI reads passwords from stdin on every invocation.
- [ ] Combined cutover evidence covers auth closure before C installation, both installed builds, isolated old-server hazard, migration preservation and repair-forward-only recovery (`ADR-050/051`).
- [ ] `password-reset/confirm` and `DELETE /v1/devices/{id}` revoke matching sessions; `DELETE /v1/devices/{id}` enforces ownership (`ADR-023`, `SEC-013`).
- [ ] Active devices capped at `MAX_ACTIVE_DEVICES` (`5`, `409 device_limit`) and `deleted_at` tombstones cannot log in (`SEC-021`, `SEC-037`).
- [ ] All queries parameterized/checked via SQLx with `.sqlx/` committed, and cross-module writes go only through owning ports (`SEC-030`, `BE-035`, `ARC-024`).
- [ ] No tokens, emails, passwords, or keys appear in `tracing` logs, metrics, or HTTP span headers (`SEC-001`, `WF-015`).
