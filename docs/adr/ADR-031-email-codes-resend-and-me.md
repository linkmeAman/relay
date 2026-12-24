# ADR-031: Six-Digit Email Codes, Resend, and `GET /v1/me` (amends ADR-023)

- **Status:** Superseded by [ADR-050](ADR-050-uniform-handle-conflict.md) and [ADR-051](ADR-051-mailbox-holder-password-at-verification.md) (listed clauses only; the rest stays in force); Superseded by [ADR-058](ADR-058-email-code-proof-outside-the-transaction.md) (only the "Atomicity → Verify and reset confirm" instruction to lock before Argon2 and its implication that all wrong submissions against the formerly newest code are counted; the rest stays in force)
- **Date:** 2026-12-09
- **Deciders:** project owner

## Context

ADR-023 sends 32-byte base64url tokens inside links to `{RELAY_PUBLIC_BASE_URL}/verify-email?token=…` and `/reset-password?token=…`. Several problems follow:

- No web route serves those links, and the app has no deep links. Users must copy a 43-character token from the email into the app.
- An unverified user whose token expired cannot get a new one. Re-registering returns `handle_taken`, or a silent `202` for the email.
- The app cannot show the signed-in user's own handle, because `whoami` is engine-local and returns ids only.

The owner chose consumer-style 6-digit codes. A 6-digit code has only 10^6 values, so:

- it cannot use ADR-023's unsalted SHA-256 storage (trivially reversible);
- it cannot use the `email_tokens.token_hash UNIQUE` constraint, because codes collide across users;
- it needs attempt limits.

## Decision

### Codes

- **Format:** 6 decimal digits, `000000`–`999999`, generated with the OS CSPRNG (uniform; rejection sampling, not `% 10^6` bias).
- **Storage:** new table `email_codes`, created by a forward-only migration `0003_email_codes.sql`:
  ```
  id uuid PK, user_id uuid FK users, purpose text CHECK in ('verify_email','reset_password'),
  code_hash text NOT NULL, attempts int NOT NULL DEFAULT 0, expires_at timestamptz NOT NULL,
  used_at timestamptz, created_at timestamptz NOT NULL DEFAULT now()
  INDEX (user_id, purpose, created_at DESC)
  ```
  - `code_hash` is an **Argon2id** PHC string made with the existing password-hashing module (`modules/auth/password.rs`).
  - `email_tokens` stays in the schema but is no longer written. A later migration may drop it.
- **Lifetimes:**
  - `verify_email`: **30 minutes**.
  - `reset_password`: **15 minutes**.
  - Issuing a new code for the same user and purpose sets `used_at = now()` on all older unused codes. Only the newest code is valid.
- **Attempts:**
  - Every wrong code for the newest active code increments `attempts`.
  - At **5** wrong attempts the code is burned (`used_at = now()`).
  - Comparison goes through Argon2 verify (constant-time).
- **One public failure (no enumeration):**
  - A wrong code, an expired, burned or used code, no code at all, and an unknown email all return the **same** `400 invalid_code` response, with the same body. For `verify_email` only, an already-verified user also gets it. Password reset works normally for verified users; test resetting a verified account.
  - When there is no candidate code (unknown email, none issued, already verified), the server still runs one Argon2 verify against a fixed dummy hash, so response time doesn't reveal whether the account exists.
  - Clients always offer "Send a new code" next to this error.
- **Atomicity (all in PostgreSQL transactions; failure accounting is committed, never rolled back):**
  - **Issue and resend:**
    - Lock the user row first (`SELECT … FROM users WHERE id = $1 FOR UPDATE`).
    - Under that lock, evaluate the 60 s and 5-per-hour limits, burn the older codes, and insert the new code.
    - Concurrent resends therefore produce at most one new code.
  - **Lock order is always user row, then code row, in every path** (issue, resend, verify, reset), so these paths can't deadlock.
  - **Verify and reset confirm:**
    - Look up the user by email, then lock the user row with `FOR UPDATE`. Next, lock the newest unused, unexpired code row for (user, purpose) with `FOR UPDATE`, then verify the code with Argon2 while both rows are locked.
    - **Wrong code:** increment `attempts` (burn it at 5), **COMMIT**, then return `invalid_code`.
    - **Right code:** in the same transaction, set `used_at`, then either set `email_verified_at` or set the new password hash and revoke sessions and devices (below). COMMIT, then return `204`.
    - Concurrent requests serialize on the row lock. A code can succeed at most once, and at most 5 wrong guesses are ever counted against one code.
  - Required PostgreSQL concurrency tests:
    - 10 parallel wrong verifies leave the code burned with `attempts ≤ 5`, and a later correct code still fails.
    - 2 parallel correct verifies give exactly one `204`.
    - 5 parallel resends insert exactly one code.
    - Mixed: parallel resend, verify and reset-confirm on one user finish with no deadlock (each completes or fails cleanly within 5 s).
- **Resend limits** (per user and purpose, counted from `email_codes.created_at`):
  - At least **60 s** between codes.
  - At most **5** codes per rolling hour.
  - Over the limit, the request still returns `202` (no enumeration) but sends nothing.
  - This is independent of the G4 IP rate limits (SEC-018…022), which stay planned.

### HTTP surface (the old token bodies are removed; no compatibility shim, because no released client depends on them)

| Endpoint | Request | Responses |
|---|---|---|
| `POST /v1/auth/register` | unchanged | unchanged. Sends a **code** email. |
| `POST /v1/auth/verify-email` | `{email, code}` | `204` verified · `400 invalid_code` (any failure: see "One public failure") · `400 invalid_request` (syntax only: code not 6 digits, or email malformed) |
| `POST /v1/auth/verify-email/resend` **(new)** | `{email}` | always `202` (no enumeration). Sends a new code only if the user exists, is unverified, not deleted, and within the limits. |
| `POST /v1/auth/password-reset/request` | `{email}` | always `202`. Sends a code within the limits. |
| `POST /v1/auth/password-reset/confirm` | `{email, code, new_password}` | `204` (sets the hash, revokes **all sessions and all devices** of the user, and kicks their WebSockets) · `400 invalid_code` (any failure) · `400 invalid_request` (password policy or syntax) |
| `GET /v1/me` **(new, bearer)** | — | `200 {user_id, handle, email, email_verified_at, created_at}` · `401` |

- New error code `invalid_code` is added to `HttpErrorCode`, `docs/protocol/http-errors.md`, the protocol fixtures, `CoreError` and the Dart `RelayErrorCode`. There is deliberately **no** separate `code_expired` code (no enumeration).

### Device-slot recovery (fixes a lockout in the current behaviour)

Today `logout` and password reset revoke sessions but leave devices counted against the 5-device limit (`infrastructure/postgres/devices.rs` counts every unrevoked device). A user with 5 stale devices therefore can't sign in, and can't reach the Devices screen to free a slot.

- **Password reset confirm** revokes all the user's devices as well as their sessions. "Signed out everywhere" then really frees every slot.
- **Client sign-out** already revokes the current device (`account_logout` → `DELETE /v1/devices/{own id}`). Keep that.
- **Copy for the `device_limit` error** tells the user both escape hatches: remove a device from another signed-in phone, **or** reset the password.
- Required test: at 5 active devices, login gives `409 device_limit`; after a password reset, login succeeds.
- `invalid_token` stays for refresh and session paths.

### Emails (plain text, ADR-024 `EmailSender`)

- **Verify:**
  - Subject: `{code} is your Relay code`.
  - Body: the code on its own line, "It expires in 30 minutes.", and the CLI hint `relay verify --email <email> <code>`.
- **Reset:**
  - Subject: `Reset your Relay password` (no code in the subject).
  - Body: the code, "It expires in 15 minutes. If you didn't ask for this, ignore this email."
- No links. `RELAY_PUBLIC_BASE_URL` is no longer used in templates. It stays in config for later deep links.
- Codes never appear in logs or traces (SEC-001). Email-send failures log only the purpose and a hashed recipient, as today.

### Clients

- **Engine and bridge (`/me` is server-derived state, so it is persisted in engine SQLite per UID-033 / UIA-027 / ADR-021):**
  - When the chat store is configured, the engine stores the latest `Me` in relay-storage's existing `settings` table (key `me`, JSON). Clear it on sign-out.
  - `account_me()` fetches from the server, persists the result, and emits a `me` change on the chat changes stream when the stored value changes.
  - `account_me_cached() -> Option<Me>` reads the local copy with no network call.
  - The app reads the cached copy, then refreshes on Chats and You entry; it re-reads on a `me` change.
  - `account_verify_email(email, code)`
  - `account_resend_verification(email)` (new)
  - `account_forgot_password(email)` (unchanged)
  - `account_reset_password(email, code, new_password)`
  - `account_me() -> Me {user_id, handle, email}` (new)
- **CLI (`apps/cli`):**
  - `relay verify --email <e> <code>`
  - `relay resend --email <e>`
  - `relay reset-password --email <e> <code>` (prompts for the new password as today)
  - `relay me`

## Consequences

- **Positive:**
  - No account-enumeration signal on any code endpoint.
  - No permanent device-limit lockout.
  - Familiar UX, and the user can type the code from any device.
  - Verification can be recovered with resend.
  - No web host is needed.
  - Brute force is bounded: 5 guesses per code and at most 5 codes per hour per account, so at most 25 guesses per hour against 10^6 values.
  - The app can show the user's own handle and email.
- **Negative:**
  - Codes are weaker than 256-bit tokens and depend on the attempt limits.
  - Argon2 verification costs CPU on every attempt (bounded by the limits).
  - The CLI and protocol fixtures must change in step.
  - The spare `email_tokens` table remains until a later cleanup migration.

## Alternatives considered

- **Keep tokens and add deep links (App Links and universal links):** needs a public HTTPS domain with `assetlinks.json` / `apple-app-site-association`, which doesn't exist (G4 hosting).
- **HMAC-SHA256 with a server pepper instead of Argon2:** faster, but adds a new secret to manage and rotate.
- **8-character alphanumeric codes:** stronger, but harder to type and not what users expect.

## Revisit when

- G4 adds IP-based rate limits (fold the per-account resend limits into the shared limiter).
- A public domain exists: add magic links alongside codes.
- An abuse signal appears: add CAPTCHA or proof-of-work on resend.

## Related rules

- `docs/adr/ADR-023` (amended: the token sections are replaced by this ADR), `ADR-024`
- `docs/governance/09_security_privacy.md` (`SEC-001`, `SEC-002`, `SEC-003`, `SEC-018`, `SEC-019`)
- `docs/governance/04_backend.md` (`BE`), `docs/governance/05_protocol.md` (`PRO`)
- `docs/governance/12_release_gates.md` (`REL-014`, `REL-017`)
