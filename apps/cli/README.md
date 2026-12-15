# Relay account CLI (development only)

Run from the workspace with `cargo run --offline -p relay-cli -- <command>`,
or build with `cargo build --offline -p relay-cli` and use `./target/debug/relay`
from the repository root (`relay` alone needs that binary on your `PATH`).
`relay help` lists every command. The default server is `http://127.0.0.1:8080`.

```sh
relay server http://127.0.0.1:8080
relay register alice alice@example.test
relay verify --email alice@example.test <code-from-Mailpit>
relay resend --email alice@example.test
relay login alice
relay me
relay whoami
relay devices
relay lookup bob
relay open bob
relay chats
relay chats <cursor-from-the-more-line>
relay history <chat-id>
relay history <chat-id> <seq>
relay send <chat-id> <text...>
relay send <chat-id> -
relay listen [cursor]
relay revoke-device <device-id>
relay forgot-password alice@example.test
relay reset-password --email alice@example.test <code-from-Mailpit>
relay refresh
relay logout
```

Register and login read one password line from stdin (LF or CRLF is removed;
other whitespace is preserved). Do not put passwords in arguments. The terminal
may echo interactive stdin; use a pipe from a secret source when needed.
Login takes the handle, not the email. `reset-password` reads the new password
from stdin the same way. `forgot-password` always prints the same message and
`reset-password` uses the six-digit code from the Mailpit reset email
(ADR-031). `verify` takes the email and the six-digit code from the
verification email, and `resend` asks for a new one (it always prints the same
message). `me` shows the signed-in handle and email from `GET /v1/me`.
Login sends platform `android` and name `relay-cli`, as required by N1 because
the server accepts only Android and iOS platforms.

Sessions live at `$RELAY_CONFIG_DIR/session.json` when overridden, otherwise
`$XDG_CONFIG_HOME/relay/session.json`, falling back to
`$HOME/.config/relay/session.json`. Unix directories are 0700 and files are 0600;
insecure existing files/directories and session-file symlinks are rejected.
Writes replace the file atomically. Changing servers clears saved credentials.
Commands that may race a running `listen` (token refresh, cursor saves, clearing
the session) hold an advisory OS lock on `session.lock` in the same directory,
re-read `session.json`, and write only if its refresh token is still the one this
process last saw. Otherwise they adopt the newer on-disk tokens first, so a
running `listen` never puts back a rotated refresh token (reusing one revokes the
whole token family, `ADR-017`). If another command replaced or removed the
session (`login`, `logout`, `server`), `listen` stops instead of overwriting it.
`listen` can therefore run in one terminal while `send`, `history` or `refresh`
run in another. A crash or disk failure after server-side rotation but before
persistence can require another login.

Authenticated commands refresh access within 60 seconds of expiry and save the
new tokens before proceeding. Explicit `refresh` always rotates once. `whoami`
shows the identifiers recorded at login; the shared refresh response contains
only a token pair and expiry, so it cannot update the saved session identifier.
`logout` signs this device out: it revokes the current device and its sessions
on the server, then clears local credentials. If the server answers
`unauthorized` or `not_found` the session had already ended, so local
credentials are still cleared; any other failure keeps them. `reset-password`
also ends every session of the account.
Diagnostics print catalogued error codes with fixed friendly text; they never
print server messages, URLs containing credentials, passwords, or tokens.

Live WebSocket commands (`send` and `listen`) connect via `relay-network`'s
`WsClient` using `Authorization: Bearer` headers (`CE-040`). `send` joins
remaining arguments with spaces (or reads one line from stdin when text is
`-`), rejects empty/whitespace input with zero connections, waits up to 10 s for
`message.accepted`, and retries once on timeout reusing the same
`client_message_id`. `listen` sends `sync.hello` from `[cursor]` or the saved
`event_cursor` (defaulting to `0`) and prints each event. For `message.new`
events with a sequence number it first fetches `#seq` via `history`, then prints
the event line and an extra `  <me|them>: <body>` line, or
`  (message #seq unavailable)` when the server's page does not contain it. Only
then does it save `event_cursor` and send `sync.ack`, so an event is never
acknowledged before its body was shown:

- Transient history failures (no response, `429`, `5xx`) are retried up to 4
  attempts with `Reconnector` backoff; if all fail, the event stays
  unacknowledged and `listen` reconnects so the server replays it.
- `401` takes the refresh path (refresh once, reconnect, replay).
- Any other rejection (for example `404`) stops `listen` with the error code
  and without saving or acknowledging the event; the next `listen` replays it.

`sync.reset_required` follows `ADR-029`. When the server sends its event `head`,
`listen` fetches a snapshot (every page of `chats` and the latest 50 messages of
each chat), prints it, saves exactly that head as `event_cursor` (even if it is
below the old cursor) and reconnects with `sync.hello` from the head, so later
events replay through normal catch-up. If the snapshot fetch fails, nothing is
saved and the next connection gets a fresh reset. If the server asks for a third
reset after two snapshots with no event or `sync.caught_up` in between, `listen`
stops. A reset without a `head` (an older server)
leaves the saved cursor and session untouched and exits with a message that
the server needs an upgrade.

`listen` renews its access token in-band (`ADR-017`): 60 s before access expiry
(or halfway through a lifetime shorter than 2 minutes) it rotates the tokens via
`POST /v1/auth/refresh` under the session lock and sends `auth.refresh` with the
new access token on the open socket, so the server does not close it with
`4001`. If another command already saved newer tokens, it sends those instead.
A renewal that fails transiently (no response, `429`, `5xx`) is retried after 5 s. `listen` still
refreshes once on close `4001`, reconnects with `Reconnector` backoff (max 5
attempts), and exits cleanly on Ctrl-C.

The server keeps one WebSocket per device and closes the older one with `4002`
when a newer one connects, so `send` while `listen` runs on the same login
closes the listener's socket with the same code as a real revocation. On `4002`,
`send` and `listen` therefore check the session with `GET /v1/me` (`ADR-031`;
it does not rotate tokens) before touching the saved session (`SEC-011`):

- Token rejected (`401`, `unauthorized`, `invalid_token`, `token_reused`): the
  session was revoked. It is cleared (unless another command already saved a
  different session) and the command exits with `session_revoked`.
- Success: another connection of this device replaced the socket and the
  session is kept. `listen` reconnects after at least 2 s, so a running `send`
  can finish first. After 3 replacements within 60 s, `listen` stops with
  "another connection for this device took over; stop the other `relay listen`
  or use a separate login". `send` exits non-zero and says the message may not
  have been confirmed; check `history` before sending it again.
- Any other failure (no response, `5xx`, an unreadable reply): the session is
  kept and the command exits non-zero, asking you to try again.

Example `listen` output:

```text
event	1	message.new	019b0000-0000-7000-8000-000000000100	#10
  them: Hello
event	2	message.new	019b0000-0000-7000-8000-000000000100	#11
  (message #11 unavailable)
caught up at 2
```

Only local development on a trusted LAN uses HTTP. Use HTTPS for deployed
environments. This credential file is not production or mobile secure storage.

## Contract and evidence

The client boundary, transport stack, private dev session file and argument
parsing follow `docs/adr/ADR-025-mvp-increments-and-cli-client.md:28–44`
(ARC-007, ARC-014, ARC-043, CE-002, CE-003, SEC-001). The paths and wire types
come only from `crates/relay-protocol/src/http.rs:11–257`; captain
`g2/tasks/N1.md:5–9` and `g2/CONTEXT.md:106–113` specify the ten-second timeout, exact crate
features, CLI commands/platform, configuration paths and refresh window.

| Behavior | Automated evidence |
| --- | --- |
| All ten HTTP methods, paths, JSON bodies, bearer headers and responses | `relay-network/tests/accounts.rs::all_account_calls_use_shared_wire_contract_and_bearer_auth` |
| Error catalog, malformed/unknown bodies and redaction | `errors_decode_catalog_codes_and_discard_untrusted_bodies` |
| Escaped handle, no credential forwarding by redirects, safe transport errors | `lookup_cannot_inject_path_query_or_fragment`, `redirects_are_not_followed_and_transport_errors_are_redacted` |
| Strict argument counts, no password argv | `args::tests::parses_all_commands`, `rejects_extra_missing_and_secret_arguments_without_echoing_them` |
| File creation/replacement modes, round-trip and symlink rejection | `session::tests::session_is_private_on_creation_and_replacement`, `round_trips_and_rejects_insecure_files_and_symlinks` |
| Refresh boundary and server switching | `refreshes_at_sixty_seconds_including_expired_sessions`, `switching_servers_clears_credentials_but_same_origin_keeps_them` |
| CLI lifecycle and output redaction | `relay-cli/tests/accounts.rs::account_commands_persist_rotate_and_clear_without_printing_secrets` |
| Rotation saved before a later request fails | `automatic_refresh_is_saved_before_a_failing_authenticated_request` |
| Logout revokes this device; an ended session still clears; other errors keep it | `relay-cli/tests/accounts.rs::logout_frees_this_device_and_survives_an_already_ended_session`, `logout_keeps_the_local_session_when_the_device_revoke_fails` |
| Forgot/reset password wire bodies and fixed messages | `relay-cli/tests/accounts.rs::forgot_and_reset_password_use_the_shared_wire_contract` |
| Login/register argument-count errors name that command | `relay-cli/tests/accounts.rs::login_and_register_errors_name_that_command` |
| Config override, help, missing session and input errors without sockets | `config_override_help_and_invalid_input_need_no_network` |
| WS send accepted, stdin `-`, error frame mapping, zero-connection empty check | `relay-cli/tests/live.rs::send_prints_accepted_sequence_and_message_id`, `send_reads_one_line_from_stdin_when_text_is_dash`, `send_error_frame_forbidden_exits_nonzero_with_friendly_message`, `send_empty_or_whitespace_body_fails_with_zero_connections` |
| WS send timeout retry reuses `client_message_id` with fresh `request_id` | `live::tests::send_timeout_retry_reuses_client_message_id_with_fresh_request_id` |
| WS listen backlog, `caught_up`, live event, `sync.ack`, persisted cursor | `relay-cli/tests/live.rs::listen_streams_backlog_caught_up_and_live_event_with_ack_and_persisted_cursor` |
| WS listen `message.new` body lookup, `me`/`them`/unavailable formatting | `live::tests::formats_message_body_lines_for_me_them_and_unavailable`, `relay-cli/tests/live.rs::listen_fetches_and_prints_message_body_and_handles_unavailable` |
| WS listen `4002` session clear, `4001` refresh, `sync.reset_required`, 5-attempt cap | `listen_clears_session_on_4002_and_exits_nonzero`, `listen_refreshes_once_on_4001_and_reconnects`, `listen_handles_sync_reset_required_and_reconnects_at_zero`, `live::tests::listen_transient_drops_exhaust_five_reconnect_attempts` |
| `4002` checked with `GET /v1/me`: revoked clears, replaced or unconfirmed keeps the session; listener reconnects, gives up after repeated replacement; `send` racing `listen` on one login | `relay-cli/tests/live.rs::send_keeps_session_when_4002_was_a_replacement`, `send_keeps_session_when_4002_cannot_be_confirmed`, `send_clears_session_on_4002_when_me_rejects_the_token`, `relay-cli/tests/listen_recovery.rs::listen_keeps_session_and_reconnects_when_4002_was_a_replacement`, `listen_stops_with_session_kept_when_repeatedly_replaced`, `send_while_listening_on_the_same_login_keeps_the_listener_session` |

The initial parser, origin-validation and file-permission tests were run red
before implementation. Socket-backed tests use only a tiny standard-library
HTTP fake, shared between both test suites; no HTTP mock dependency was added.

WF-009 / SOL-007 review note: this single authorized account slice exceeds 400
changed lines because it includes two new consumers, secure file persistence,
and request/CLI contract tests. The sequential account tests exceed 60 lines
to verify each complete lifecycle without duplicating setup or weakening
assertions. Production functions and handwritten files remain within the
60/400-line guidelines. Mobile secure storage is deferred to its approved increment.
