# relay-core

Account orchestration and the engine-owned Tokio runtime for Increment 2a. The architecture boundary comes from `prj-docs/04_repository_structure.md:176`, ADR-018, ADR-025, ARC-008, and CE-001..CE-018.

| Folder/file | Responsibility |
|---|---|
| `src/lib.rs` | Intentional service, lifecycle, error, identity, and shared HTTP type exports. |
| `src/runtime.rs` | Process-wide runtime, composition root, lifecycle, cancellation, and task draining. |
| `src/error.rs` | Flat typed failures with stable codes and sanitized text. |
| `src/account/mod.rs` | Account use cases, one-refresh retry, and serialized session operations. |
| `src/account/ports.rs` | AccountApi transport contract. |
| `src/account/network.rs` | relay-network adapter; no HTTP implementation here. |
| `src/chat/` | Chat HTTP port and adapter, asynchronous encrypted store handle, and local-first use cases. |
| `src/chat/snapshot.rs` | ADR-029 snapshot fetch and atomic reset with the captured event head. |
| `src/chat_runtime.rs` | Lazy per-account chat configuration, recovery, and session invalidation. |
| `tests/chat.rs` | Local chat, history, pending send, and encrypted store checks. |
| `src/account/session.rs` | Memory-only access token, secure-storage DTO, identity, and session events. |
| `tests/accounts.rs` | Account/fake regression suite. |
| `tests/support/` | In-memory AccountApi fake with recorded calls and injected failures. |
| `tests/support/snapshot.rs` | Scripted snapshot API/transport and four ADR-029 acceptance tests, included by `tests/sync_driver.rs`. |
| `tests/runtime.rs` | Single-runtime lifecycle and hot-restart regression. |

`EngineRuntime::start` reattaches to the same `Arc` for the same active configuration. To change the server URL, call shutdown before start. The runtime has two workers named `relay-engine-worker`; pause/resume currently transition state without a socket or sync driver. Chat storage is configured separately with `chat_configure(data_dir, key)` and lazily opened by `chat()` after sign-in. Each user gets `relay-<user_id>.db`, recovered through relay-storage before StoreHandle opens it; the 32-byte key stays in memory. Session identity changes drop the runtime's chat handle; identical credential rotations retain it. Callers must finish using returned handles before switching accounts (`src/chat_runtime.rs:39`, `:53`, `:67`, `:121`). Shutdown cancels the root, waits up to five seconds, then aborts stragglers and waits for future destruction, clears chat configuration, and drops its store. The Tokio pool remains process-owned for restart. Release configuration rejects plaintext server URLs. Evidence: `src/runtime.rs:61`, `src/runtime.rs:90`, `src/runtime.rs:138`, `src/runtime.rs:257`; contract: CE-005..CE-013, CE-020, CE-025, CE-048.

The chat sync driver lifecycle lives in `DriverSupervisor` (`src/chat/supervisor.rs`), which owns the single live driver, its cancellation token, and the task that forwards its events. A paused engine runs no driver and reports `SyncState::Offline { retry_in_ms: 0 }` (0 means no retry is scheduled); `resume` starts a new driver. Subscribers from `chat_changes()` and `chat_state()` survive pause and restart, and a cancelled driver's events are never forwarded. Evidence: the `chat::supervisor::tests` module.

Account operations use the existing HTTP request/response types and transport (`../relay-protocol/src/http.rs:24`, `../relay-network/src/lib.rs:69`). Device revocation, lookup, and device listing retry once after `unauthorized`; session operations hold one mutex across request, refresh, and retry to prevent concurrent single-use refresh reuse. Rotation is published before retry. Logout revokes the current device and clears locally on success, unauthorized, token reuse, or not-found. Transport failures remain visible and preserve the active session. Evidence: `src/account/mod.rs:128`, `src/account/mod.rs:152`, `src/account/mod.rs:193`; contract: SEC-001, SEC-027/028, CE-042.

Access tokens stay in the private session and have no bridge DTO. Only the platform secure-storage service may consume `StoredSession` or `SessionEvent::Rotated`; neither belongs in public UI state or logs. The capacity-one watch channel keeps the latest rotation or sign-out even when no listener is attached. New listeners must consume the initial value before awaiting changes (`src/account/session.rs:8`, `src/account/mod.rs:44`).

The current refresh response contains no replacement session ID (`../relay-protocol/src/http.rs:123`), although the server rotates sessions. `StoredSession.session_id` and `whoami.session_id` therefore retain login/restored metadata after refresh; do not use this value for authorization or claim it is the active access-token session ID. The server still authorizes every protected request.

Validation: `all_public_account_flows_use_the_port`, `refresh_retries_once_and_publishes_rotation_before_retry`, `second_unauthorized_stops_retrying_and_signs_out`, `logout_unauthorized_or_not_found_still_signs_out`, `revoking_current_device_signs_out_but_network_logout_failure_keeps_session`, `latest_event_coalesces_and_credentials_are_redacted`, `no_session_no_network_and_invalid_platform_is_rejected`, `refresh_rejection_signs_out_and_non_auth_errors_do_not_refresh`, `simultaneous_requests_share_one_refresh_rotation`, `single_runtime_idempotent_start_lifecycle_and_shutdown_drains`, and `shutdown_aborts_stalled_tasks_and_waits_for_future_drop`.

```sh
cargo test --offline --locked -p relay-core
```

Review notes: SOL-018 deviation: AccountApi has nine methods because it serves the single account caller role explicitly required by APP1. WF-009 deviation: the two-crate account/runtime/FFI slice exceeds 400 handwritten lines because its lifecycle, credential handoff, adapter, generated ABI, and tests must land together. Existing HTTP transport tests remain in relay-network; this suite uses its fake without sockets. No new external dependencies are added by this crate.

Chat reads conversations and confirmed messages from SQLite; server history fills short local pages. Sends validate and persist pending rows before notifying the outbound driver (`src/chat/mod.rs`); the account service supplies refresh-on-unauthorized authentication. Tests: `local_chat_backfill_and_pending_send`, `wrong_key_is_a_typed_error`, `server_message_activity_only_moves_forward`. Server timestamps drive conversation activity; confirmed messages use sequence ordering (CE-008, CE-018, CE-027, CE-035, CE-036).

Snapshot reset retains the current connection's `sync.reset_required.head` before fetching all conversation pages and the latest `HISTORY_DEFAULT_LIMIT` (50) messages per conversation. This client limit is the captain's CONTEXT §29 decision. Mapping follows ChatService, including empty bodies for parked messages (`src/chat/mod.rs:54`, `src/chat/mod.rs:132`; `src/chat/snapshot.rs:21`). Only after every fetch succeeds does the existing storage transaction replace synced state and store exactly that head, even below the old cursor, while keeping pending sends (`../relay-storage/src/lib.rs:281`). The driver then hellos from that head; sends and Live wait for catch-up. A missing head stops with ResetRequired and leaves storage intact. Fetch/validation/store errors use the existing Offline/reconnect path; the connection-local head and awaited snapshot work cannot complete on a later connection (`src/chat/sync_driver.rs:239`, `src/chat/sync_driver.rs:281`, `src/chat/sync_driver.rs:392`). No new endpoint, dependency, schema, or bridge API is needed (ADR-029, CE-033, PRO-038).

Acceptance evidence: `sync_snapshot_reset_atomic_preserves_pending_sends` (zero/lower head, paginated conversations, parked mapping, notifications, pending order and catch-up gate), `sync_snapshot_reset_replays_concurrent_events` (omitted and overlapping snapshot messages replay contiguously), `sync_snapshot_reset_missing_head_preserves_state`, and `sync_snapshot_reset_ignores_abandoned_completion` (list/history/body failures, transactional store rollback, then a fresh head after reconnect).

Review reasons (SOL-006/SOL-007): the snapshot test module keeps its scripted fake, fixture, and four related acceptance tests together; the reset function keeps fetch, validation, and its single atomic commit in one use case. Existing driver sizes remain unchanged in responsibility; its edits are the two reset arms plus one connection-local head declaration, preserving the concurrent runtime task's spawn signature.
