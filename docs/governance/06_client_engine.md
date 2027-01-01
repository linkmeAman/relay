# Client Engine Rules

**Scope:** Governs the shared Rust client engine crates (`relay-core`, `relay-sync`, `relay-storage`, `relay-network`, and `relay-bridge`), covering crate boundaries, Tokio runtime lifecycle, FFI bridge safety, SQLCipher persistence and migrations, sans-I/O sync and ordering, and WebSocket transport and authentication. Workspace crate architecture complements `02_architecture.md` (ARC rules); wire schemas defer to `05_protocol.md` (PRO rules); Flutter integration rules live in `07_ui_structure.md` (UIA rules).

## 1. Crate Boundaries and Safety

### CE-001 — Client crate internal dependency boundaries
- **Level:** MUST
- **Rule:** Client crates MUST obey the internal dependency graph: `relay-bridge` depends on `relay-core` only; `relay-core` depends on `relay-domain`, `relay-protocol`, `relay-storage`, `relay-sync`, `relay-network`, and `relay-observability`; `relay-sync` and `relay-network` depend only on `relay-domain`, `relay-protocol`, and `relay-observability`; `relay-storage` depends only on `relay-domain` and `relay-observability`; none MAY depend on `relay-server`.
- **Why:** Preserves clean hexagonal boundaries, sans-I/O testability, and server/client isolation.
- **Source:** doc 04 §2; doc 04 §3
- **Enforced by:** ci:check_architecture.py; ci:cargo-deny
- **Gate:** G0

### CE-002 — Exclusive external I/O and FFI crate ownership
- **Level:** MUST NOT
- **Rule:** Client crates MUST NOT leak I/O, UI/Flutter types, or FFI dependencies across boundaries: `rusqlite` MUST appear only in `relay-storage`, `tokio-tungstenite` (client) and `reqwest` (`default-features = false`, `rustls`) only in `relay-network` (and `reqwest` MUST NOT appear in any other client crate or `relay-cli`), `flutter_rust_bridge` and Flutter/Dart-specific types only in `relay-bridge`, and no client crate MAY depend on `axum`, `tower-http`, `sqlx`, or `redis` outside dev-dependencies.
- **Why:** Prevents transport, storage, and FFI concerns from coupling into core logic or pulling server or OpenSSL dependencies into client binaries.
- **Source:** doc 04 §2; doc 04 §3; ADR-025
- **Enforced by:** ci:cargo-deny; ci:check_architecture.py
- **Gate:** G0

### CE-003 — No unsafe code, panicking unwraps, or anyhow in client libraries
- **Level:** MUST NOT
- **Rule:** Client crates MUST NOT use `unsafe` in `relay-core`, `relay-sync`, `relay-storage`, or `relay-network` (`#![forbid(unsafe_code)]`), MUST NOT use `anyhow` in non-test library code (use `thiserror`), and MUST NOT allow `clippy::unwrap_used`, `clippy::expect_used`, or `clippy::panic` in non-test code.
- **Why:** Eliminates FFI-crossing panics and unchecked memory unsafety in mobile binaries.
- **Source:** doc 03 §2; ADR-018; GOV
- **Enforced by:** lint:clippy; ci:cargo-test
- **Gate:** G0

### CE-004 — Observability redaction in client crates
- **Level:** MUST
- **Rule:** Client crates MUST emit diagnostics exclusively through `relay-observability` redaction helpers (see SEC-001).
- **Why:** Prevents sensitive user data and credentials from leaking into device logs or crash reports.
- **Source:** doc 03 §6; doc 04 §3; doc 02 §7
- **Enforced by:** test:redaction; review:Do client logs and tracing spans pass every field through relay-observability redaction?
- **Gate:** G5

## 2. Runtime and Lifecycle

### CE-005 — Single Tokio runtime per process behind EngineRuntime
- **Level:** MUST
- **Rule:** `relay-core` MUST own at most one Tokio runtime per process behind a single `EngineRuntime` handle; `relay-sync`, `relay-storage`, `relay-network`, and `relay-bridge` MUST NOT construct their own Tokio runtime.
- **Why:** Avoids thread explosion, duplicate reactor pools, and leaked background tasks across mobile lifecycles.
- **Source:** ADR-018; doc 03 §8
- **Enforced by:** ci:check_architecture.py; test:runtime-lifecycle
- **Gate:** G1

### CE-006 — Fixed mobile worker thread count
- **Level:** MUST
- **Rule:** On Android and iOS targets, `EngineRuntime` MUST configure a fixed Tokio worker thread count starting at 2 (`worker_threads(2)`).
- **Why:** Bounds memory and thread overhead on mobile devices while supporting concurrent network and storage orchestration.
- **Source:** ADR-018
- **Enforced by:** runtime:tokio-worker-threads; review:Does EngineRuntime configure worker_threads(2) on mobile targets?
- **Gate:** G1

### CE-007 — Task tracking with CancellationToken and JoinSet
- **Level:** MUST
- **Rule:** Every async task spawned by `EngineRuntime` or `relay-network` MUST receive a `CancellationToken` and be spawned into a tracked `JoinSet`; detached `tokio::spawn` calls MUST NOT be used.
- **Why:** Guarantees deterministic cancellation and clean task draining on pause, hot restart, and shutdown.
- **Source:** ADR-018; doc 03 §2
- **Enforced by:** lint:clippy; review:Are all spawned tasks tracked in a JoinSet with CancellationToken?
- **Gate:** G1

### CE-008 — No blocking calls on Tokio worker threads
- **Level:** MUST NOT
- **Rule:** Client crates MUST NOT execute blocking I/O, synchronous SQLite/SQLCipher calls, or CPU-heavy operations directly on Tokio async worker threads; blocking work MUST run via `tokio::task::spawn_blocking` or a dedicated database worker thread.
- **Why:** Prevents worker-pool starvation that stalls WebSocket heartbeats, cancellation, and FFI responsiveness.
- **Source:** ADR-018
- **Enforced by:** test:runtime-lifecycle; review:Are all synchronous SQLite and file operations offloaded from Tokio workers?
- **Gate:** G5

### CE-009 — Explicit engine lifecycle state machine
- **Level:** MUST
- **Rule:** `EngineRuntime` MUST enforce the state machine `Stopped -> Starting -> Online | Offline -> Paused -> Stopping -> Stopped` (plus `Paused -> Starting | Online | Offline` on resume) and MUST reject invalid state transitions with a typed error.
- **Why:** Ensures UI, storage, and transport share a single consistent lifecycle model without race conditions.
- **Source:** doc 03 §8; ADR-018
- **Enforced by:** test:runtime-lifecycle
- **Gate:** G5

### CE-010 — Idempotent start for Flutter hot restart
- **Level:** MUST
- **Rule:** `EngineRuntime::start(config)` MUST be idempotent across repeated invocations, including Flutter hot restart, returning or reattaching to the active runtime handle without spawning duplicate runtimes or background tasks.
- **Why:** Flutter hot restart re-runs Dart `main()` inside an existing native process and would otherwise leak runtimes and sockets.
- **Source:** ADR-018; doc 01 §4
- **Enforced by:** test:runtime-lifecycle; gate-review:G1
- **Gate:** G1

### CE-011 — Pause closes socket and flushes storage
- **Level:** MUST
- **Rule:** Calling `EngineRuntime::pause()` MUST cancel active network tasks, close any open WebSocket connection, flush pending SQLite writes, and transition the engine to `Paused`.
- **Why:** Prevents OS background suspension from severing sockets mid-write or draining battery with background retries.
- **Source:** ADR-018; doc 03 §8
- **Enforced by:** test:runtime-lifecycle; gate-review:G5
- **Gate:** G5

### CE-012 — Resume reconnects immediately once and syncs
- **Level:** MUST
- **Rule:** Calling `EngineRuntime::resume()` from `Paused` MUST attempt one immediate WebSocket reconnect without initial backoff, run cursor sync via `sync.hello`, and transition to `Online` (or `Offline` and enter backoff if the attempt fails).
- **Why:** Restores message delivery immediately when the user foregrounds the app without waiting on stale backoff timers.
- **Source:** ADR-018; doc 03 §3; doc 03 §8
- **Enforced by:** test:runtime-lifecycle; test:network-reconnect
- **Gate:** G5

### CE-013 — Shutdown cancels tasks and drains with bounded timeout
- **Level:** MUST
- **Rule:** Calling `EngineRuntime::shutdown()` MUST cancel the root `CancellationToken`, await `JoinSet` completion up to a configured bounded timeout (default 5 seconds), abort any remaining tasks after timeout, close the database handle, and transition to `Stopped`.
- **Why:** Prevents shutdown hangs on stalled sockets while guaranteeing no tasks outlive engine teardown.
- **Source:** ADR-018; doc 03 §8; GOV
- **Enforced by:** test:runtime-lifecycle; runtime:shutdown-timeout
- **Gate:** G1

## 3. FFI and Bridge Boundary

### CE-014 — No Rust panic crosses the FFI boundary
- **Level:** MUST NOT
- **Rule:** Rust panics MUST NOT unwind across the FFI boundary; every exported entrypoint in `crates/relay-bridge/src/api.rs` MUST wrap execution in a panic guard (`std::panic::catch_unwind` or equivalent) and convert caught panics into a typed bridge error.
- **Why:** Unwinding across FFI is undefined behavior and crashes the mobile host process without recoverable UI feedback.
- **Source:** ADR-018; doc 01 §4
- **Enforced by:** runtime:catch_unwind; test:bridge-panic-guard
- **Gate:** G1

### CE-015 — Typed flat bridge-safe error enum
- **Level:** MUST
- **Rule:** `relay-bridge` MUST map all internal `relay-core` errors and caught panics into a single flat bridge-safe error enum carrying stable machine-readable error codes and user-safe diagnostic messages without internal stack traces or secrets (see SEC-001).
- **Why:** Keeps the FFI contract stable across refactors and lets Dart map errors cleanly to localized UI messages.
- **Source:** ADR-018; doc 04 §3; GOV
- **Enforced by:** test:bridge-api; review:Does relay-bridge expose only a flat bridge-safe error enum?
- **Gate:** G1

### CE-016 — Bounded bridge notification streams with coalescing
- **Level:** MUST
- **Rule:** Event streams exposed by `relay-bridge` to Dart MUST use bounded channels (capacity at most 64 or `watch`-based dirty coalescing) that emit coarse "changed" notifications and coalesce backlogged updates rather than buffering unbounded queues.
- **Why:** Protects mobile memory when the Dart UI thread falls behind during bursty sync catch-up.
- **Source:** ADR-018; doc 02 §2; GOV
- **Enforced by:** test:bridge-stream-backpressure; review:Are all bridge streams bounded and coalesced?
- **Gate:** G1

### CE-017 — Generated bridge files never edited; CI drift check
- **Level:** MUST NOT
- **Rule:** Generated bridge files (`crates/relay-bridge/src/frb_generated.rs` and `apps/mobile/lib/bridge/generated/`) MUST NOT be edited manually; CI MUST regenerate bindings from `crates/relay-bridge/src/api.rs` and fail on any uncommitted diff.
- **Why:** Prevents handwritten edits from being silently overwritten and ensures Dart/Rust ABI signatures stay synchronized.
- **Source:** doc 04 §3; doc 04 §4
- **Enforced by:** ci:bridge-codegen-check
- **Gate:** G1

### CE-018 — Small coarse-grained bridge API backed by SQLite state
- **Level:** MUST
- **Rule:** `relay-bridge` MUST remain a thin translation facade over `relay-core` exposing only coarse-grained commands and SQLite query methods, MUST NOT contain sync, protocol, or storage logic, and MUST NOT mirror live in-memory message collections across FFI.
- **Why:** Keeps SQLite as the single client state source (see `07_ui_structure.md`, UIA rules) and avoids dual-state synchronization bugs.
- **Source:** doc 02 §2; doc 03 §8; doc 04 §3
- **Enforced by:** review:Does relay-bridge delegate all logic to relay-core and query state from SQLite?
- **Gate:** G5

## 4. Local Storage and Migrations

### CE-019 — SQLCipher encryption always enabled
- **Level:** MUST
- **Rule:** `relay-storage` MUST compile `rusqlite` with SQLCipher and issue `PRAGMA key` on every opened database; unencrypted plaintext SQLite files MUST NOT be opened in non-test builds. On Apple platforms it MUST use `bundled-sqlcipher` (CommonCrypto); on Android it MUST use `bundled-sqlcipher-vendored-openssl` (OpenSSL compiled from source and statically linked) as the SQLCipher crypto provider only (ADR-026), never as network TLS.
- **Why:** Protects cached messages, conversations, and pending sends at rest on mobile devices with a verified per-platform SQLCipher crypto provider.
- **Source:** ADR-010; doc 03 §2; doc 03 §6; ADR-026
- **Enforced by:** ci:cargo-deny; test:storage-encryption; gate-review:G1
- **Gate:** G1

### CE-020 — Database key supplied at init, never generated or stored by Rust
- **Level:** MUST
- **Rule:** `EngineRuntime::start` MUST receive the SQLCipher key from the Dart platform secure-storage adapter (Keychain/Android Keystore); Rust client crates MUST NOT generate, hardcode, log, or write the SQLCipher key to disk.
- **Why:** Keeps key custody in OS hardware-backed secure storage rather than plaintext files or Rust binaries.
- **Source:** ADR-010; doc 03 §8; doc 04 §3
- **Enforced by:** review:Is the SQLCipher key passed exclusively from caller init config without Rust persistence?
- **Gate:** G5

### CE-021 — Parameterized SQL queries only in relay-storage
- **Level:** MUST
- **Rule:** Every SQL statement in `relay-storage` MUST use bound parameters; queries MUST NOT be constructed via string formatting or interpolation.
- **Why:** Eliminates SQL injection risks from message content, identifiers, or sync payloads.
- **Source:** doc 03 §6
- **Enforced by:** lint:clippy; review:Do all relay-storage queries use bound parameters?
- **Gate:** G5

### CE-022 — Core client SQLite tables
- **Level:** MUST
- **Rule:** `relay-storage` MUST maintain the five core tables `conversations`, `messages`, `pending_sends`, `sync_state`, and `settings` as the local client store. `relay-storage` also keeps the local-only table `drafts` (ADR-061).
- **Why:** Standardizes local persistence across sync, outgoing queue, and UI queries.
- **Source:** doc 03 §8
- **Enforced by:** test:storage-migrations
- **Gate:** G5

### CE-023 — Forward-only transactional embedded migrations
- **Level:** MUST
- **Rule:** Client schema migrations MUST reside exclusively in `crates/relay-storage/migrations/`, be forward-only and embedded in the Rust binary, track version via `PRAGMA user_version`, and execute inside a single transaction at engine init before any table access.
- **Why:** Guarantees atomic upgrades without partial schemas or external SQL file dependencies on mobile.
- **Source:** ADR-010; doc 04 §4
- **Enforced by:** test:storage-migrations; ci:check_architecture.py
- **Gate:** G5

### CE-024 — Refuse newer on-disk schema version
- **Level:** MUST
- **Rule:** If on-disk `PRAGMA user_version` is greater than the highest migration version known to `relay-storage`, the engine MUST refuse to open the database and return an explicit incompatible-schema error without modifying or deleting the file.
- **Why:** Prevents silent corruption or data loss if a user downgrades the application binary.
- **Source:** ADR-010; doc 02 §6
- **Enforced by:** test:storage-migrations
- **Gate:** G5

### CE-025 — Recovery preserves pending_sends on migration or corruption failure
- **Level:** MUST
- **Rule:** If a migration or database integrity check fails for a reason other than a newer schema version, `relay-storage` MUST export the `pending_sends` rows, recreate and migrate a fresh SQLCipher database, re-import them, and trigger a full server resync, unless the rows cannot be scanned completely or `ADR-043` stops the recovery; then it MUST stop and keep the damaged files. Recovery MUST NEVER drop `pending_sends` (rows that cannot be decoded stay in the kept originals); only the user may, by discarding a failed send (`ADR-032`) or confirming a reset after a warning (`ADR-043`). The guest database of `ADR-083` never holds `pending_sends` and has no server, so for it the export, the re-import and the resync do not apply; the rest does.
- **Why:** Treats synced history as a rebuildable cache while ensuring unsent user messages survive storage recovery.
- **Source:** ADR-010; ADR-043; ADR-083; doc 03 §8
- **Enforced by:** test:storage-recovery
- **Gate:** G5

### CE-026 — Historical schema fixtures for every released version
- **Level:** MUST
- **Rule:** Every released `PRAGMA user_version` schema MUST have a committed fixture in `crates/relay-storage/tests/fixtures/` and an automated migration test upgrading from that fixture to the latest version while asserting `pending_sends` preservation.
- **Why:** Catches breaking SQLite schema changes before they ship to existing user devices.
- **Source:** ADR-010; doc 01 §6; doc 03 §8
- **Enforced by:** test:migration-fixtures; ci:cargo-test
- **Gate:** G5

### CE-027 — Outgoing messages persisted before submission
- **Level:** MUST
- **Rule:** `relay-core` MUST persist every outgoing message to `pending_sends` with a client-generated UUIDv7 `client_message_id` and local creation timestamp before attempting network transmission.
- **Why:** Guarantees offline sends survive app termination, crashes, and transport failures without losing user input.
- **Source:** ADR-010; doc 01 §5; doc 03 §2
- **Enforced by:** test:pending-send-persistence
- **Gate:** G5

## 5. Sync, Ordering, and Reconciliation

### CE-028 — Sans-I/O sync state machine with ports
- **Level:** MUST
- **Rule:** `relay-sync` MUST implement cursor advancement, gap detection, reset handling, reconciliation, and retry scheduling as a deterministic sans-I/O state machine operating over persistence and transport traits; `relay-core` MUST supply the concrete adapters using `relay-storage` and `relay-network`.
- **Why:** Decouples protocol correctness from sockets and SQLite so complex failure interleavings can be exhaustively property-tested.
- **Source:** doc 04 §3; GOV
- **Enforced by:** ci:check_architecture.py; test:proptest
- **Gate:** G0

### CE-029 — Atomic batch application and cursor advancement
- **Level:** MUST
- **Rule:** `relay-core` and `relay-storage` MUST apply each incoming event batch and advance `sync_state.event_cursor` inside a single SQLite transaction before `relay-network` sends a batched `sync.ack`.
- **Why:** Prevents a crash mid-batch from either losing unapplied events or advancing the cursor past unpersisted state.
- **Source:** doc 02 §3.2; doc 02 §6
- **Enforced by:** test:sync-atomicity
- **Gate:** G5

### CE-030 — Idempotent event application
- **Level:** MUST
- **Rule:** Applying any server event (`message.new`, `message.delivered`, `message.read`, `conversation.created`, `message.deleted`) MUST be idempotent so replaying already-applied `event_seq` values produces identical local database state.
- **Why:** Makes crash recovery between local commit and `sync.ack` safe under at-least-once delivery.
- **Source:** doc 02 §3.2; ADR-015; doc 02 §6
- **Enforced by:** test:sync-idempotency; test:proptest
- **Gate:** G5

### CE-031 — Handshake via sync.hello and paged catch-up
- **Level:** MUST
- **Rule:** After WebSocket authentication, `relay-sync` MUST send `sync.hello` with the local `event_cursor` and protocol `version`, apply incoming pages (default 500 events per page) until `sync.caught_up`, and only then transition to live event streaming.
- **Why:** Ensures every reconnect catches up from the exact durable per-user event position before accepting live traffic.
- **Source:** doc 02 §3.2; doc 03 §3
- **Enforced by:** test:sync-catchup
- **Gate:** G5

### CE-032 — Gap detection discards and resyncs from cursor
- **Level:** MUST
- **Rule:** If a received event has `event_seq != local_cursor + 1`, `relay-sync` MUST discard the out-of-sequence event without advancing `event_cursor` and send `sync.hello` from `local_cursor` to resync.
- **Why:** Prevents silent message gaps when frames are dropped or reordered across reconnects.
- **Source:** doc 02 §3.2; doc 02 §6
- **Enforced by:** test:sync-gap-recovery; test:proptest
- **Gate:** G5

### CE-033 — Snapshot reset on sync.reset_required
- **Level:** MUST
- **Rule:** On receiving `sync.reset_required`, the client MUST record the user's event head captured before the snapshot starts, fetch the snapshot (conversation list plus latest N messages per conversation), atomically replace synced local state while preserving `pending_sends`, store the captured event head as `event_cursor`, and resume sync from that cursor, except when ADR-056's limit of two snapshot attempts without intervening durable event progress is exhausted: on a third reset request the client MUST start no snapshot, advance no cursor, preserve credentials, committed state and `pending_sends`, stop automatic sync, and publish `ConnectionFailed` until explicit retry or lifecycle resume starts a fresh budget.
- **Why:** Recovers clients whose cursors expired past the 30-day server event log retention floor without losing pending sends or events written during snapshot fetch.
- **Source:** doc 02 §3.2; ADR-015; ADR-056
- **Enforced by:** test:sync-snapshot-reset
- **Gate:** G5

### CE-034 — Resend pending messages in creation order after sync
- **Level:** MUST
- **Rule:** `relay-sync` MUST resend unacknowledged `pending_sends` rows only after `sync.caught_up`, including after snapshot reset, in ascending local creation order, reusing each row's original `client_message_id`.
- **Why:** Preserves user send ordering and relies on server idempotency keys rather than creating duplicate messages.
- **Source:** doc 02 §3.2; doc 02 §6; ADR-056
- **Enforced by:** test:pending-send-resend; test:proptest
- **Gate:** G5

### CE-035 — Deduplicate own messages by message_id and client_message_id
- **Level:** MUST
- **Rule:** When `message.accepted` or an own-user `message.new` event arrives, `relay-sync` and `relay-storage` MUST deduplicate against `pending_sends` and `messages` using both `message_id` and `client_message_id`, promoting the pending entry to confirmed without creating a duplicate row.
- **Why:** Prevents sent messages from appearing twice when acceptance and the sender's own `user_events` stream both deliver the message.
- **Source:** doc 02 §3.4
- **Enforced by:** test:sync-dedup; test:proptest
- **Gate:** G5

### CE-036 — Confirmed ordering by sequence_number; never trust client clocks
- **Level:** MUST
- **Rule:** Confirmed messages in a conversation MUST be ordered strictly by server-assigned `sequence_number` (displaying server `created_at`), with `pending_sends` ordered after all confirmed messages by local creation time; client clocks MUST NEVER be used to order confirmed messages.
- **Why:** Guarantees identical conversation history across devices regardless of device clock skew.
- **Source:** doc 02 §3.1; doc 02 §6
- **Enforced by:** test:message-ordering
- **Gate:** G5

### CE-037 — Failed terminal state restricted to non-retryable errors
- **Level:** MUST
- **Rule:** `relay-sync` MUST transition a `pending_sends` row to terminal `failed` (halting automatic retries) only on non-retryable error codes (`forbidden`, `idempotency_conflict`, `invalid_frame`); retryable errors (`rate_limited`, `unavailable`, `internal`) and disconnects MUST keep the row queued for retry.
- **Why:** Avoids silently abandoning messages during transient server or network outages while stopping doomed retries.
- **Source:** doc 03 §3; GOV
- **Enforced by:** test:pending-send-errors
- **Gate:** G5

### CE-038 — Tolerance for unknown JSON fields and event types
- **Level:** MUST
- **Rule:** `relay-protocol` and `relay-sync` MUST ignore unknown optional JSON fields and unknown `event_type` values without failing deserialization or stalling `event_cursor` advancement.
- **Why:** Allows additive server protocol evolution without breaking older mobile client binaries.
- **Source:** doc 03 §3
- **Enforced by:** test:protocol-compat
- **Gate:** G5

### CE-039 — Property-based tests for sync state machine convergence
- **Level:** MUST
- **Rule:** `crates/relay-sync` MUST include `proptest` suites verifying that arbitrary sequences of dropped frames, duplicate events, reordered deliveries, sequence gaps, and mid-apply crashes converge to the exact server conversation and message state.
- **Why:** Catches subtle state-machine edge cases that hand-written example tests miss.
- **Source:** doc 01 §6; doc 04 §3
- **Enforced by:** test:proptest; ci:cargo-test
- **Gate:** G5

## 6. Network Transport and Client Authentication

### CE-040 — Header authentication on WebSocket upgrade, never query strings
- **Level:** MUST
- **Rule:** `relay-network` MUST transmit the access token in the `Authorization: Bearer <token>` HTTP header on WebSocket upgrade and MUST NEVER place access tokens, refresh tokens, or session credentials in URL query strings.
- **Why:** Prevents bearer credentials from appearing in proxy, load-balancer, or client URL logs.
- **Source:** ADR-017
- **Enforced by:** test:network-ws-auth; review:Are tokens sent exclusively via Authorization header on upgrade?
- **Gate:** G5

### CE-041 — In-band auth.refresh before 15-minute access token expiry
- **Level:** MUST
- **Rule:** `relay-core` and `relay-network` MUST rotate the refresh token over HTTPS and send an in-band `auth.refresh` frame with the fresh access token before the 15-minute access token expires, preventing expiry past the 30-second server grace window.
- **Why:** Eliminates periodic WebSocket reconnect storms when short-lived access tokens expire.
- **Source:** ADR-017; doc 03 §6
- **Enforced by:** test:network-token-refresh
- **Gate:** G5

### CE-042 — Token residency and refresh rotation persistence
- **Level:** MUST
- **Rule:** Access tokens MUST reside in `relay-core` memory only and MUST NEVER be written to SQLite or plaintext files; refresh tokens MUST remain managed via the Flutter `secure_storage` adapter and updated immediately upon rotation.
- **Why:** Minimizes blast radius of local storage access and keeps single-use refresh tokens synchronized with the server family.
- **Source:** ADR-017; doc 03 §6; doc 02 §7
- **Enforced by:** test:token-residency; review:Are access tokens memory-only and rotated refresh tokens persisted via secure_storage?
- **Gate:** G5

### CE-043 — Deterministic WebSocket private close-code handling
- **Level:** MUST
- **Rule:** `relay-network` MUST handle server private close codes deterministically per `doc 03 §3`: `4001` refreshes token and reconnects, stopping automatic attempts after three qualifying post-refresh failures as specified in ADR-042; `4002` clears local session state, stops reconnecting, and signals local sign-out; `4003` stops reconnecting and signals update-required; `4008` reconnects and resyncs; `4009` backs off before reconnecting; `4010` reconnects with jittered backoff; `4012` stops automatic reconnect without clearing credentials.
- **Why:** Aligns client recovery with server revocation, version enforcement, backpressure, and drain semantics.
- **Source:** doc 03 §3; ADR-017; ADR-040; ADR-042
- **Enforced by:** test:network-close-codes
- **Gate:** G5

### CE-044 — Exponential reconnect backoff with full jitter and healthy reset
- **Level:** MUST
- **Rule:** Reconnect attempts in `relay-network` MUST use exponential backoff with 1 s base, factor 2, 60 s cap, and full jitter (`[0, delay]`), resetting the backoff counter only after 30 s of healthy connected operation.
- **Why:** Prevents synchronized client reconnect storms during rolling deploys or server recovery.
- **Source:** doc 03 §3; doc 02 §6
- **Enforced by:** test:network-reconnect
- **Gate:** G5

### CE-045 — Dead-connection detection after 45 seconds of silence
- **Level:** MUST
- **Rule:** `relay-network` MUST treat a WebSocket connection that receives no frame (including WebSocket `ping`/`pong`) for 45 seconds as dead, close it, and initiate reconnect.
- **Why:** Detects half-open mobile network connections promptly after the server's 20-second ping interval lapses.
- **Source:** doc 03 §3
- **Enforced by:** test:network-heartbeat
- **Gate:** G5

### CE-046 — Client enforcement of protocol limits and outbound buffer
- **Level:** MUST
- **Rule:** `relay-network` and `relay-core` MUST reject outbound messages exceeding the 8 KiB max body or 64 KiB max frame size before transmission and MUST bound the per-connection outbound queue to at most 256 frames.
- **Why:** Matches server limits locally so oversized payloads fail fast and slow networks exert bounded backpressure.
- **Source:** doc 03 §3; doc 03 §6
- **Enforced by:** test:network-limits
- **Gate:** G5

### CE-047 — No persistent background WebSocket while paused
- **Level:** MUST NOT
- **Rule:** Mobile client crates MUST NOT hold open a persistent background WebSocket or spawn OS keep-alive services while `Paused`; background message wake-ups MUST rely on APNs/FCM push hints paired with sync on `resume()`.
- **Why:** Complies with iOS and Android background execution restrictions and avoids battery drain.
- **Source:** ADR-011; doc 03 §8
- **Enforced by:** test:runtime-lifecycle; gate-review:G6
- **Gate:** G5

### CE-048 — TLS required outside local development and test harnesses
- **Level:** MUST
- **Rule:** `relay-network` MUST connect exclusively over `https://` and `wss://` with TLS certificate validation enabled in all non-local and non-test builds, rejecting plaintext `http://` and `ws://` endpoints.
- **Why:** Enforces transport confidentiality and integrity for all messages and credentials in transit.
- **Source:** ADR-013; doc 03 §6
- **Enforced by:** test:network-tls; review:Does relay-network reject non-TLS endpoints in release configurations?
- **Gate:** G5

## New decisions introduced by this file

- **CE-003:** Requires `#![forbid(unsafe_code)]` in `relay-core`, `relay-sync`, `relay-storage`, and `relay-network`, denies clippy `unwrap_used`/`expect_used`/`panic` in non-test client code, and requires `thiserror` instead of `anyhow` in libraries so panics cannot cross FFI.
- **CE-013:** Sets a concrete default 5-second bounded timeout for `EngineRuntime::shutdown()` when awaiting `JoinSet` task teardown before aborting stragglers.
- **CE-015:** Requires `relay-bridge` to expose a single flat bridge-safe error enum with stable error codes and sanitized messages across FFI.
- **CE-016:** Sets the concrete bound for `relay-bridge` notification streams at capacity <= 64 (or `watch`-based dirty coalescing) to prevent unbounded UI queues.
- **CE-028:** Formalizes `relay-sync` as a strict sans-I/O state machine driven exclusively through persistence and transport traits implemented by `relay-core`.
- **CE-037:** Fixes the exact set of non-retryable error codes (`forbidden`, `idempotency_conflict`, `invalid_frame`) that transition `pending_sends` to terminal `failed`, keeping all other errors queued for retry.
