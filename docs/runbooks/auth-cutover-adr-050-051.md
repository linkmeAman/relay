# Runbook: the ADR-050 / ADR-051 authentication cutover

One maintenance window for one server, one phone and the Mac `relay` executables. The new server requires a password chosen at verification; the old one ignores it and keeps the registration password while answering `204`. **The order below is mandatory, and repair is forward only: never start the old server again** (`ADR-051`, `REL-017`, `BE-042` exception of `ADR-050`).

Run every command from the repository root of the server checkout. Keep passwords, codes, tokens, addresses, serials and the tunnel URL out of notes, issues and commits (`SEC-001`). Keep the record of this run outside the repository.

`<old>` is the revision the running server was built from. `<new>` is the merge commit of the change on `main`.

## 0. Before the window

1. Rehearse in isolation. It starts its own containers, needs no network and removes them:

   ```sh
   python3 scripts/cutover-rehearsal.py
   ```

   The last line must be `ALL PASS`.
2. Record what exists. Stop and postpone if there is an installation not on this list.

   ```sh
   git rev-parse HEAD                                        # <old>, if the server runs from this checkout
   adb -s <serial> shell dumpsys package dev.relay.app | grep -E 'versionName|versionCode|lastUpdateTime'
   which -a relay; ls -l target/debug/relay target/release/relay 2>/dev/null
   shasum -a 256 <each relay executable found>
   ```

   The CLI has no version command: record the revision each executable was built from and its checksum.
3. Have the client C ready: the phone APK built from `<new>` (published release per [release.md](../release.md), signed with the same key as the installed app, or a debug build if the phone runs a debug build) and a checkout at `<new>` for the CLI.

## 1. Close authentication and drain

1. Stop the public route first: `Ctrl-C` on the tunnel (`cloudflared`), if one runs.
2. Stop the server with `Ctrl-C` (or `kill -TERM <pid>`). Shutdown drains in-flight auth and email tasks. Leave PostgreSQL and mail running.
3. Check that nothing is listening; both commands must print nothing:

   ```sh
   lsof -nP -iTCP:8080 -sTCP:LISTEN
   pgrep -x relay-server
   ```
4. Keep a private dump for forward repair only (it holds password hashes; store it outside the repository, delete it after the cutover, and never use it to bring the old server back):

   ```sh
   umask 077
   podman compose -f infrastructure/docker/compose.yml exec -T postgres pg_dump -U relay -Fc relay > <private path>/relay-before-cutover.dump
   ```
5. Note the counts that the migration must preserve:

   ```sh
   podman compose -f infrastructure/docker/compose.yml exec -T postgres psql -U relay -d relay -Atc "
     select count(*), count(email_verified_at), count(deleted_at) from users;
     select purpose, count(*), sum(attempts), max(expires_at) from email_codes where used_at is null group by purpose order by purpose;"
   ```

## 2. Install client C (server still stopped)

1. Phone:

   ```sh
   adb -s <serial> install -r <relay apk built from <new>>
   adb -s <serial> shell dumpsys package dev.relay.app | grep -E 'versionName|versionCode|lastUpdateTime'
   ```

   Check: open Relay, sign out if signed in, **I already have an account → Enter email code**. The screen must show a blank **Choose your password** field. Do not uninstall the app.
2. Mac: rebuild every CLI copy recorded in step 0, or delete it.

   ```sh
   git checkout <new>
   cargo build --locked -p relay-cli
   ./target/debug/relay help | grep -- '--handle'
   shasum -a 256 target/debug/relay
   ```

   Check: the `verify` line shows `[--handle <replacement>]`.

If either check fails, or another installation turns up, stop here. Authentication stays closed.

## 3. Migrate once and start the combined server

```sh
git rev-parse HEAD                       # must be <new>
set -a; source .env; set +a
cargo run --locked -p relay-server -- migrate
podman compose -f infrastructure/docker/compose.yml exec -T postgres psql -U relay -d relay -Atc "
  select max(version) from _sqlx_migrations where success;
  select indexname from pg_indexes where tablename = 'users' order by 1;"
cargo run --locked -p relay-server
```

Expected: version `6`; `users_handle_verified_uidx` present and `users_handle_key` absent. Repeat the counts of step 1.5: users and active codes are unchanged (codes may have passed their expiry meanwhile). Keep `RELAY_BIND_ADDR` on loopback and **no tunnel running** until step 5. A migration that fails changes nothing; see [Repair forward](#repair-forward).

## 4. Smoke-test both installations while closed

Use synthetic `example.com` accounts and read codes from the local Mailpit (`http://127.0.0.1:8025`). If the server sends through a real provider, use inboxes you own instead. Read passwords with `read -rs` so they do not enter shell history.

1. CLI, promotion with a chosen password:

   ```sh
   export RELAY_CONFIG_DIR="$(mktemp -d)"
   R=./target/debug/relay
   $R server http://127.0.0.1:8080
   read -rs SIGNUP_PW; read -rs CHOSEN_PW
   printf '%s\n' "$SIGNUP_PW" | $R register cutover_one cutover-one@example.com
   printf '%s\n' "$SIGNUP_PW" | $R register cutover_one cutover-two@example.com
   printf '%s\n' "$SIGNUP_PW" | $R register cutover_one cutover-three@example.com     # kept for step 6
   printf '%s\n' "$CHOSEN_PW" | $R verify --email cutover-one@example.com <code one>   # Email verified.
   printf '%s\n' "$SIGNUP_PW" | $R login cutover_one                                   # invalid_credentials
   sleep 2
   printf '%s\n' "$CHOSEN_PW" | $R login cutover_one                                   # Logged in.
   ```
2. CLI, handle conflict and retry:

   ```sh
   printf '%s\n' "$CHOSEN_PW" | $R verify --email cutover-two@example.com <code two>   # handle_taken
   printf '%s\n' "$CHOSEN_PW" | $R verify --email cutover-two@example.com <code two> --handle cutover_two   # Email verified.
   ```
3. CLI, recovery and revocation (still signed in as `cutover_one`):

   ```sh
   $R forgot-password cutover-one@example.com
   read -rs RESET_PW
   printf '%s\n' "$RESET_PW" | $R reset-password --email cutover-one@example.com <reset code>   # Password changed.
   $R devices                                                                           # unauthorized
   ```
4. Old client without a password:

   ```sh
   curl -sS -X POST http://127.0.0.1:8080/v1/auth/verify-email \
     -H 'content-type: application/json' \
     -d '{"email":"cutover-one@example.com","code":"000000"}'
   ```

   Expected: `{"code":"invalid_request","message":"invalid request"}`.
5. Phone: connect it to the closed server and run [phone-test.md](../qa/phone-test.md) sections 3 (sign-up, choose the password; the sign-up password must then fail) and 5 (reset). A debug build uses `adb reverse tcp:8080 tcp:8080`. A release build accepts only `https://`: start a new quick tunnel, give its URL to nobody, and stop it if a step fails.
6. Phone, handle conflict, using the third pending account of step 4.1 (its handle now belongs to `cutover-one`): sign out, open **I already have an account → Enter email code**, enter `cutover-three@example.com`, its code (tap **Send me a code** if it expired), choose a password and tap **Verify email and set password**. Expected: "That username is taken. Choose another; your password will be set when verification succeeds.", with the code and password kept. Enter another handle and submit again. Expected: "Email verified. Sign in with the password you just chose." Sign in with the new handle and that password.
7. Unset the variables and remove the temporary profile: `unset SIGNUP_PW CHOSEN_PW RESET_PW; rm -rf "$RELAY_CONFIG_DIR"; unset RELAY_CONFIG_DIR`.

## 5. Record and reopen

Record `<new>` as the server revision, the installed phone build, the CLI revision and checksum, and pass or fail for each step above. Reopen for the owner's two installations (start the tunnel) **only when both passed**. Delete the dump of step 1.4.

**Prerequisite for opening to anyone else:** do not open the server to the public or to external testers until the timing follow-up is fixed and re-measured with `scripts/auth-timing.py`. Failure timing differs between account states, so response times can show whether an account exists and in which state (open point in the [threat model](../security/g2-auth-threat-model.md)). The owner's own two installations may be used after the cutover without it.

Accounts that were pending before the cutover keep their codes and attempts. They now choose a password at verification; an expired code needs **Send a new code** or `relay resend`. Accounts verified before the cutover keep their passwords: this change does not find or repair one that was already taken over.

## Repair forward

- Keep authentication closed: no tunnel, and stop the server if it misbehaves.
- Fix on a branch, merge, rebuild from the new `main` commit, and rerun from step 3 (install the clients again if they changed).
- Never start a binary built before `<new>`, never retry a client without `new_password`, and never recreate the global unique constraint on `users.handle`. Nothing stops an old binary from starting against the migrated database, so check `git rev-parse HEAD` before every start, including `scripts/dev.sh`.
- If the migration itself refuses (duplicate verified handles or an unexpected foreign key), nothing was changed. Keep the server stopped, fix the data or the migration forward with the owner's decision, and run `migrate` again.
