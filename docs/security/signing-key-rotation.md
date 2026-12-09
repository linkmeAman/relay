# Access Token Signing Key Rotation Runbook

**Governs:** `SEC-007` (`docs/governance/09_security_privacy.md:57`), `doc 03 §6` (`prj-docs/03_technology_stack.md:357`), `ADR-024`, `OPS-038` (`docs/governance/11_operations.md:323`).
**Automated test evidence:** `server/relay-server/tests/signing_key_rotation.rs` (`SQLX_OFFLINE=true cargo test -p relay-server --test signing_key_rotation`).

> **Secret handling (`SEC-001`, `SEC-032`):** Never commit key files, `.env` files, or real PASERK `k4.secret.*` values to source control, and never paste secrets or tokens into logs, tickets, or terminal transcripts.

## Mechanism summary

- **Keyring loader:** `TokenKeyring::from_file` (`server/relay-server/src/modules/auth/tokens.rs:89`) reads the JSON file specified by `RELAY_TOKEN_KEYS_FILE` (`server/relay-server/src/config/mod.rs:122`) at server startup (`server/relay-server/src/bootstrap.rs:117`).
- **Key file schema (`KeyFile` in `tokens.rs:37-47`):**
  ```json
  {
    "active_kid": "<active-key-id>",
    "keys": [
      { "kid": "<key-id>", "secret": "<paserk-k4-secret-from-keygen>" }
    ]
  }
  ```
- **Validation (`TokenKeyring::new`, `tokens.rs:55-74`):** Startup refuses (`AuthError::KeyConfig`) any key file with an empty `kid`, a duplicate `kid`, an invalid PASERK secret, or an `active_kid` that is absent from `keys`.
- **Signing & verification (`tokens.rs:100-134`):** `TokenKeyring::issue` signs access tokens with `active_kid` and writes `{"kid": "<active_kid>"}` into the PASETO `v4.public` footer. `TokenKeyring::verify` extracts `kid` from the untrusted footer and verifies against that entry in `keys`; unknown `kid` values are rejected (`AuthError::InvalidToken`).
- **Access-token TTL constants (`tokens.rs:15-16`):**
  - `ACCESS_TOKEN_LIFETIME`: **15 minutes** (`Duration::minutes(15)`)
  - `ACCESS_TOKEN_LEEWAY`: **30 seconds** (`Duration::seconds(30)`)
  - Maximum validity window after issuance is `ACCESS_TOKEN_LIFETIME + ACCESS_TOKEN_LEEWAY` = **15 minutes 30 seconds**.

## Triggers (when to rotate)

1. **Scheduled rotation:** Routine operational rotation (e.g., quarterly) or following operator/infrastructure access changes.
2. **Compromise / suspected exposure (emergency):** Immediate rotation if the key file, host backup, secret store, or server process memory may have been exposed.

## Pre-checks and diagnosis

- Confirm `RELAY_TOKEN_KEYS_FILE` points to the target key file with `0600` permissions.
- Check server startup logs for `invalid token key configuration` (`AuthError::KeyConfig`) or elevated `401 unauthorized` responses during a rotation.
- Confirm the current `active_kid` and retained `kid`s in the key file without printing or copying the `secret` fields.

## Scheduled rotation procedure (zero-downtime)

Perform these steps in order across all server instances so verification keys overlap before signing shifts and before the old key is retired:

1. **Generate the new key via the bootstrap command** to a fresh temporary path (`keygen` refuses to overwrite existing files and sets mode `0600`; `server/relay-server/src/bootstrap.rs:65-100`):
   ```sh
   relay-server keygen /tmp/relay-next-key.json
   ```
   Record the printed `<new_kid>` (format `k-YYYYMMDD-<8-hex-chars>`).
2. **Add `<new_kid>` as non-active:** Copy the `{"kid": "<new_kid>", "secret": "..."}` object from the temporary file into the `keys` array of `RELAY_TOKEN_KEYS_FILE`. Keep `"active_kid"` set to `<old_kid>`. Securely delete `/tmp/relay-next-key.json`.
3. **Deploy / restart** all server instances so every verifier loads both `<old_kid>` and `<new_kid>`.
4. **Switch `active_kid` to `<new_kid>`:** Update `"active_kid"` in `RELAY_TOKEN_KEYS_FILE` from `<old_kid>` to `<new_kid>` while retaining `<old_kid>` in `keys`, then **deploy / restart** all server instances.
   - New access tokens carry `kid = <new_kid>` in their footer.
   - Existing access tokens signed with `<old_kid>` continue to verify during the overlap window.
5. **Wait >= access-token TTL + leeway:** Wait at least `ACCESS_TOKEN_LIFETIME + ACCESS_TOKEN_LEEWAY` (**15 minutes 30 seconds** per `tokens.rs:15-16`; allow **>= 20 minutes** operationally) so every unexpired `<old_kid>` access token expires naturally.
6. **Remove `<old_kid>` from `keys`:** Delete the `<old_kid>` entry from the `keys` array in `RELAY_TOKEN_KEYS_FILE`.
7. **Deploy / restart** all server instances so `<old_kid>` is no longer accepted.

## Compromise path (immediate rotation)

When key compromise is confirmed or suspected, do **not** keep `<old_kid>` in `keys` for the overlap window:

1. **Generate a fresh key** to a staging path:
   ```sh
   relay-server keygen /tmp/relay-emergency-key.json
   ```
2. **Replace `RELAY_TOKEN_KEYS_FILE` immediately** with only the new key (`active_kid = <new_kid>`, `keys = [<new_kid>]`), removing the compromised `<old_kid>` entry immediately. Ensure file mode remains `0600` and remove any staging file.
3. **Deploy / restart all server instances immediately.**
4. **Expected session recovery:**
   - All access tokens signed by the compromised `<old_kid>` fail verification immediately (`401 unauthorized` on HTTP / WebSocket upgrade).
   - Refresh tokens are opaque SHA-256-hashed credentials stored in PostgreSQL (`sessions.refresh_token_hash`, `SEC-005`), independent of `TokenKeyring`. Clients automatically re-authenticate by calling `POST /v1/auth/refresh` to obtain a fresh access token signed with `<new_kid>` (or log in again if sessions were also revoked).
   - Server restart closes existing WebSocket connections gracefully (`SIGTERM` in `bootstrap.rs:180-190`); clients reconnect after refreshing their access token.
   - If broader host or database compromise is suspected, also revoke affected user sessions/devices and rotate database/SMTP credentials.

## Verification

1. **Startup health:** Confirm every restarted instance passes startup config validation without `AuthError::KeyConfig` errors.
2. **Issuance & verification:** Authenticate via `POST /v1/auth/login` or `POST /v1/auth/refresh`, confirm the returned `access_token` succeeds against a protected endpoint (e.g., `GET /v1/devices`), and optionally inspect only the public footer JSON to verify `kid == <new_kid>` without logging the token (`SEC-001`).
3. **Retired-key rejection:** After step 7 (or emergency replacement), verify an access token carrying `<old_kid>` is rejected with `401 unauthorized`.
4. **Automated suite:** Run `SQLX_OFFLINE=true cargo test -p relay-server --test signing_key_rotation`.

## Rollback

- **During scheduled rotation before removing `<old_kid>` (steps 2–5):**
  1. Set `"active_kid"` back to `<old_kid>` in `RELAY_TOKEN_KEYS_FILE` while keeping `<new_kid>` in `keys`, and deploy / restart so tokens already issued under `<new_kid>` still verify.
  2. Wait at least `ACCESS_TOKEN_LIFETIME + ACCESS_TOKEN_LEEWAY` (**15 minutes 30 seconds**, `tokens.rs:15-16`) before removing `<new_kid>` from `keys` and redeploying.
- **After `<old_kid>` was removed in scheduled rotation:**
  - If `<old_kid>` was removed too early (before 15 m 30 s) and is **not** compromised, temporarily re-add `<old_kid>` to `keys` (keeping `active_kid = <new_kid>`) and redeploy until the full window expires; otherwise, clients recover via `POST /v1/auth/refresh`.
- **During compromise rotation:**
  - **Never** restore a compromised `<old_kid>`. If `<new_kid>` has a configuration issue, run `relay-server keygen` again to generate a brand-new replacement key, install it as the sole key, and redeploy.
