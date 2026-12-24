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
relay read <chat-id> <seq>
relay send <chat-id> <text...>
relay send <chat-id> -
relay listen [cursor]
relay revoke-device <device-id>
relay forgot-password alice@example.test
relay reset-password --email alice@example.test <code-from-Mailpit>
relay refresh
relay logout
```

Register, verify and login read one password line from stdin (LF or CRLF is removed;
other whitespace is preserved). Do not put passwords in arguments. Interactive
terminals disable echo and the suspend character (`VSUSP`, and `VDSUSP` where
supported) while reading the password, refuse lines containing raw Ctrl-Z, print
one newline on stderr after the read, and restore terminal settings on success,
EOF, Ctrl-Z refusal, read error, `SIGINT`, or `SIGTERM` (flushing unread terminal
input on signal and exiting with `128 + signal`). Failing to disable echo or
suspend is an error; piped stdin keeps the exact one-line behavior.
Login takes the handle, not the email. `reset-password` reads the new password
from stdin the same way. `forgot-password` always prints the same message and
`reset-password` uses the six-digit code from the Mailpit reset email
(ADR-031). `verify` takes the email and the six-digit code from the
verification email, and `resend` asks for a new one (it always prints the same
message). Choose the sign-in password at verification. If the handle is taken,
retry with the same code and `--handle <replacement>`, entering the password again.
`me` shows the signed-in handle and email from `GET /v1/me`.
Login sends platform `android` and name `relay-cli`, as required by N1 because
the server accepts only Android and iOS platforms.

Sessions live at `$RELAY_CONFIG_DIR/session.json` when overridden, otherwise
`$XDG_CONFIG_HOME/relay/session.json`, falling back to
`$HOME/.config/relay/session.json`. Unix directories are 0700 and files are 0600;
insecure existing files/directories and session-file symlinks are rejected.
Writes replace the file atomically. Changing servers clears saved credentials.
Commands that may race a running `listen` (server selection, login, token refresh,
cursor saves, clearing the session) hold an advisory OS lock on `session.lock` in
the same directory, re-read `session.json`, and reconcile against the current
on-disk server and session before writing. Refresh and cursor saves keep the
newest tokens and cursor, so a running `listen` never puts back a rotated refresh
token (reusing one revokes the whole token family, `ADR-017`). If another command
replaced or removed the session (`login`, `logout`, `server`), `listen` stops
instead of overwriting it. `listen` can therefore run in one terminal while
HTTP-only commands such as `chats`, `history`, or `refresh` run in another
(for `send`, use a second `RELAY_CONFIG_DIR` device profile, because
`connection.lock` below refuses `send` on the listener's own profile). A crash or
disk failure after server-side rotation but before persistence can require
another login.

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

`relay history` prints tab-separated `#sequence`, creation time, sender, escaped
body, and receipt status as the last column. Incoming messages use `-`; outgoing
messages show `sent`, `delivered`, or `read` from the peer's confirmed cursors.
If the chat summary cannot be loaded, all statuses are `-` and stderr reports
`receipt status unavailable`. `relay read <chat-id> <seq>` reports success only
after server confirmation; it waits up to 10 seconds and leaves the saved event
cursor unchanged. A session refresh that is already running may finish and be
saved after that limit, and waiting for another command's session lock can add
time too. `relay read` needs a synced profile: if it reports that the server
asked for a history reset, run `relay listen` until it prints `caught up`, stop
it, and run `relay read` again. Like `send`, it requires a free connection lock.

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
- `401` takes the HTTP-read auth recovery path (refresh or reuse an already-rotated
  token, reconnect, replay), bounded separately from socket rejections (3
  consecutive HTTP-read `401`s without `sync.caught_up` stop with `connection failed`
  and exit status 4, keeping the saved session).
- Any other rejection (for example `404`) stops `listen` with the error code
  and without saving or acknowledging the event; the next `listen` replays it.

Each event must directly follow the cursor (`PRO-037`). An event after a gap, a
repeated one or a lower one is discarded: `listen` does not fetch its body, print,
save or acknowledge it, but reconnects with the usual backoff and sends
`sync.hello` from its cursor again.

`sync.reset_required` follows `ADR-029`. When the server sends its event `head`,
`listen` fetches a snapshot (every page of `chats` and the latest 50 messages of
each chat), prints it, saves exactly that head as `event_cursor` (even if it is
below the old cursor) and reconnects with `sync.hello` from the head, so later
events replay through normal catch-up. If the snapshot fetch fails, nothing is
saved and the next connection gets a fresh reset.

`listen` makes at most two snapshot attempts without event progress in between
(`ADR-056`). An attempt counts before its first request, so failed ones count too.
Only an event that directly follows the cursor and raises the saved
`event_cursor` allows two more; a snapshot, a reconnect, a token refresh and
`sync.caught_up` do not. After `relay listen <cursor>` with a cursor below the
saved one, the first event therefore does not count as progress. On the third
reset, `listen` fetches nothing, keeps the saved session and cursor, and exits
with status 1 and a message that the server repeatedly requested a history reset.
Two failed snapshots on a bad network are enough for this. Running `listen` again
starts a fresh count.

A reset without a `head` (an older server) never starts a snapshot and does not
count as an attempt. It leaves the saved cursor and session untouched and exits
with a message that the server needs an upgrade, or with the repeated-reset
message when both attempts are already used.

`listen` renews its access token in-band (`ADR-017`): 60 s before access expiry
(or halfway through a lifetime shorter than 2 minutes) it rotates the tokens via
`POST /v1/auth/refresh` under the session lock and sends `auth.refresh` with the
new access token on the open socket, so the server does not close it with
`4001`. If another command already saved newer tokens, it sends those instead.
A renewal that fails transiently (no response, `429`, `5xx`) is retried after 5 s. `listen` still
refreshes on close `4001`, clears the session on close `4002` (unless
another command already saved a different session), reconnects with
`Reconnector` backoff (max 5 attempts), and exits cleanly on Ctrl-C.

On close `4012` (`ADR-040`: a newer connection of this device replaced this
one), `listen` prints `replaced` and exits with status 3; `send` exits with
status 3 too. Neither refreshes, reconnects or clears anything: the saved
session and cursor stay, and running the command again reconnects. The
connection lock below stays in force. In production, the server emits `4012`
only after the owner's phone and Mac clients are upgraded (`ADR-040`).

On close `4001` (or a `401` upgrade), `listen` refreshes (or reconnects with a
token already rotated in-band or by another command before refreshing) and
reconnects. The first rejection since `sync.caught_up` only refreshes (or tries
the rotated token); after the third later rejection, each made with a refreshed
token, `listen` prints `connection failed` and exits with status 4 (`ADR-042`).
The saved session and cursor stay, so running `listen` again retries with a
fresh count. Transient drops and transient refresh failures (`429`, `5xx`,
transport) neither count nor reset; transient refresh failures retry with the
existing bounded reconnect backoff. Only `sync.caught_up` resets the count. A
confirmed credential rejection on refresh clears the saved session only if it is
still the same one (`CE-043`).

HTTP-read `401`s (`history` or `sync.reset_required` snapshot fetches) do not
count as socket rejections; they have their own consecutive bound of 3, reset by
`sync.caught_up`, keeping the saved session and cursor and ending in the same
`connection failed` message and exit status 4. A snapshot `401` also counts as a
snapshot attempt, so snapshots alone reach the limit of two attempts first.

On close `4002`, both `send` and `listen` clear the saved session at once and
exit with `session_revoked`; they do not check the session first (`CE-043`,
`PRO-020`). The server keeps one WebSocket per device and currently closes the
older socket with the same `4002` when a newer one connects (see the Accepted
`ADR-040`). So two commands of one login must never be connected at the same
time: `listen` holds an exclusive OS lock on `connection.lock` in the config
directory while it runs, and `send` holds it for its one exchange. A `send`
started while `listen` runs on the same `RELAY_CONFIG_DIR` fails at once,
opens no socket, sends nothing and asks you to send from a second device
profile (another `RELAY_CONFIG_DIR`, logged in there). A second `listen` is
refused the same way. The OS releases the lock when the holder exits, so a
crashed listener never leaves a stale lock. Commands that use only HTTP
(`history`, `chats`, `refresh`, ...) can still run next to `listen`.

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
| Piped password whitespace, LF/CRLF, EOF and unchanged bodies across all four commands | `relay-cli/tests/accounts.rs::piped_password_preserves_lf_crlf_whitespace_and_eof_across_all_four_commands` |
| Hidden terminal password read (no echo, suspend disabled during read and restored, raw Ctrl-Z refused without stopping, stderr prompt/newline, flag restoration on success, EOF, `SIGINT`, and `SIGTERM`, input flush on signal, post-read signal exit) | `relay-cli/tests/pty_password.rs`, `terminal::unix::tests` |
| WS send accepted, stdin `-`, error frame mapping, zero-connection empty check | `relay-cli/tests/live.rs::send_prints_accepted_sequence_and_message_id`, `send_reads_one_line_from_stdin_when_text_is_dash`, `send_error_frame_forbidden_exits_nonzero_with_friendly_message`, `send_empty_or_whitespace_body_fails_with_zero_connections` |
| WS send timeout retry reuses `client_message_id` with fresh `request_id` | `live::tests::send_timeout_retry_reuses_client_message_id_with_fresh_request_id` |
| WS listen backlog, `caught_up`, live event, `sync.ack`, persisted cursor | `relay-cli/tests/live.rs::listen_streams_backlog_caught_up_and_live_event_with_ack_and_persisted_cursor` |
| WS listen `message.new` body lookup, `me`/`them`/unavailable formatting | `live::tests::formats_message_body_lines_for_me_them_and_unavailable`, `relay-cli/tests/live.rs::listen_fetches_and_prints_message_body_and_handles_unavailable` |
| WS listen `4002` session clear, `4001` refresh, `sync.reset_required`, 5-attempt cap | `listen_clears_session_on_4002_and_exits_nonzero`, `listen_refreshes_once_on_4001_and_reconnects`, `listen_handles_sync_reset_required_and_reconnects_at_zero`, `live::tests::listen_transient_drops_exhaust_five_reconnect_attempts` |
| `4002` during `send` clears the session without a `GET /v1/me` check; `send` and a second `listen` refuse while `listen` runs on one config directory, open no socket, and work again after the listener dies | `relay-cli/tests/live.rs::send_clears_session_on_4002_without_checking_me`, `relay-cli/tests/listen_recovery.rs::send_refuses_while_listen_runs_and_works_after_the_listener_dies`, `session::tests::connection_lock_is_exclusive_and_released_on_drop` |
| `4001` after a refresh: the third counted rejection stops `listen` with `connection failed` and exit status 4, keeps the session and cursor; transient drops and transient refresh failures neither count nor reset; already-rotated tokens are tried before refreshing; `sync.caught_up` resets; rejected refresh clears matching session | `relay-cli/tests/live.rs::listen_stops_after_three_post_refresh_rejections_and_keeps_session`, `listen_retries_transient_refresh_failure_without_counting_or_resetting`, `listen_clears_session_on_rejected_refresh`, `listen_caught_up_resets_the_post_refresh_rejection_count`, `tests::connection_failed_has_its_own_message_and_exit_status` |
| HTTP-read `401`s (`history` and `snapshot`) do not count as socket rejections, use a consecutive bound of 3 reset by `sync.caught_up`, and stop with `connection failed` and exit status 4 | `relay-cli/tests/listen_recovery.rs::listen_history_401_has_own_bound_of_three_and_resets_on_caught_up`, `listen_snapshot_401_has_own_bound_of_three_and_resets_on_caught_up` |
| At most two snapshot attempts, failed ones included, without a saved contiguous event in between; `sync.caught_up`, snapshots, refreshes, discarded events and an event below the saved cursor do not refill; the third reset (with or without a head) stops with exit status 1, keeps session and cursor, and a new run starts fresh | `listen::budget_tests`, `session::tests::commit_cursor_reports_an_advance_over_the_cursor_on_disk`, `relay-cli/tests/listen_recovery.rs::listen_reset_loop_exits_one_and_every_run_gets_two_attempts` |
| Gap, repeated and lower events are not fetched, printed, saved or acknowledged; `listen` resyncs from its cursor | `relay-cli/tests/listen_recovery.rs::listen_discards_gap_and_duplicate_events_and_resyncs`, `listen::budget_tests::gap_duplicate_and_lower_events_are_discarded_and_do_not_refill` |
| `4012` stops `listen` with `replaced` and exit status 3, keeps the session and cursor, makes no second connection, and a later `listen` resumes; `send` keeps the session and does not retry | `relay-cli/tests/live.rs::listen_stops_on_4012_keeps_session_and_does_not_reconnect`, `relay-cli/tests/live.rs::send_keeps_session_on_4012_without_retrying`, `tests::replaced_has_its_own_message_and_exit_status` |

The initial parser, origin-validation and file-permission tests were run red
before implementation. Socket-backed tests use only a tiny standard-library
HTTP fake, shared between both test suites; no HTTP mock dependency was added.

WF-009 / SOL-007 review note: this single authorized account slice exceeds 400
changed lines because it includes two new consumers, secure file persistence,
and request/CLI contract tests. The sequential account tests exceed 60 lines
to verify each complete lifecycle without duplicating setup or weakening
assertions. Production functions and handwritten files remain within the
60/400-line guidelines. Mobile secure storage is deferred to its approved increment.
