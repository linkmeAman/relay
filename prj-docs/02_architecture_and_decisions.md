# Relay: Architecture and Architecture Decision Records

**Status:** Proposed
**Version:** 0.2
**Date:** 7 December 2026

## Changes from v0.1

- Added the ordering model (per-conversation sequence) and the sync model (per-user event log with one cursor).
- Defined receipts per user and per device (ADR-016).
- Replaced "E2EE if included" with an explicit decision: E2EE-ready design, not E2EE in MVP (ADR-013).
- Clarified ADR-009: Redis pub/sub wake-ups first, NATS later; no connection registry needed.
- Added ADR-014 to ADR-020: sequence allocation, event log, receipts, WebSocket auth and revocation, runtime ownership, retention, backup targets.
- Added failure mode table and presence design.

## 1. Architectural direction

Relay is a Rust-first, multi-client communication platform.

- Mobile presentation: Flutter initially.
- Shared client engine: reusable Rust crates.
- Backend: Rust with Axum and Tokio.
- Persistence: PostgreSQL on the server, SQLite (SQLCipher) on devices.
- Ephemeral state and wake-ups: Redis.
- Durable event streaming: NATS JetStream only when justified (ADR-009).
- Desktop: evaluate Tauri 2 later, reusing compatible Rust crates.

The architecture separates presentation, application/domain logic, transport, and infrastructure.

## 2. Logical architecture

### Mobile client

Flutter UI → generated Dart/Rust bridge → Rust client engine → SQLite (SQLCipher) + WebSocket transport.

Flutter owns presentation, navigation, accessibility, secure-storage access, and platform-facing UI. Rust owns domain operations, protocol handling, local persistence, retry logic, and synchronization.

**State rule:** SQLite is the client's source of UI state. The engine writes to SQLite and emits lightweight "changed" notifications over the bridge; the UI re-queries. This avoids duplicating state on both sides of the FFI boundary.

### Backend

HTTP/WebSocket transport → application use cases → domain rules → infrastructure adapters.

The initial deployment is one modular backend process (gateway and application in the same binary). Internal modules have clear boundaries but are not separate services.

### Data and event flow

- PostgreSQL is the source of truth for accepted messages, conversation history, and each user's event log.
- The transactional outbox records "doorbell" events in the same transaction as the message. Outbox rows trigger gateway wake-ups and push notifications; they do not carry the authoritative data.
- Gateways deliver by reading the user's event log after the device cursor. A lost or duplicated wake-up therefore cannot lose or duplicate data.
- Redis stores presence and carries pub/sub wake-ups. It is never authoritative.
- Object storage (Phase 2) holds attachment bytes; PostgreSQL stores metadata.

### Gateway wake-up path

A `WakeBus` abstraction has three implementations over time:

1. In-process broadcast (single instance MVP).
2. Redis pub/sub with one channel per user. Each gateway subscribes to `user:{id}` when that user's first device connects and unsubscribes when the last disconnects. This removes the need for a connection registry. The same channel carries control signals (for example "session revoked").
3. NATS JetStream, only if durable stream processing or replay across consumers is required.

Because wake-ups are hints, each gateway also runs a safety poll per connected device (initially every 15 seconds) comparing the user's event head to the device's delivered position.

## 3. Core design models

### 3.1 Ordering model

- Every message in a conversation has a `sequence_number` allocated from a per-conversation counter row inside the send transaction (ADR-014).
- Sequence numbers are strictly increasing and gapless for committed messages.
- Clients render confirmed messages by `sequence_number`. Pending (unconfirmed) local messages are shown after confirmed ones, ordered by local creation time.
- Server timestamps are authoritative for display; client clocks are never trusted for ordering.

### 3.2 Sync model

Two cursors, two purposes:

| Cursor | Scope | Purpose |
|---|---|---|
| `sequence_number` | per conversation | History pagination and message ordering |
| `event_seq` | per user | Catch-up of everything that changed for that user across all conversations |

Client algorithm:

1. Connect and authenticate.
2. Send `sync.hello` with the local `event_cursor` and protocol version.
3. Server streams events with `event_seq > cursor` in pages (default 500), then sends `sync.caught_up`, then continues with live events.
4. Client applies each batch and advances the cursor in the same SQLite transaction, then acknowledges the cursor (batched).
5. If a received `event_seq` is not exactly `cursor + 1`, the client discards it and requests a resync from its cursor.
6. If the cursor is older than the server's retention floor, the server replies `sync.reset_required`. The client fetches a snapshot (conversation list plus latest N messages per conversation), records the user's event head captured before the snapshot began, and resumes from there.
7. After sync completes, the client resends unacknowledged pending messages in creation order using the same `client_message_id`.

Applying events is idempotent. A client crash between applying and acknowledging replays safely.

### 3.3 Delivery and read semantics

- **Accepted:** the server durably committed the message. Sender sees "sent".
- **Delivered:** at least one of the recipient's devices acknowledged an event cursor covering the message. Sender sees "delivered" (user-level).
- **Read:** the recipient user marked the conversation read up to a sequence number. Sender sees "read" (user-level).
- Read state is a per-user, per-conversation cursor (`last_read_sequence`), not a per-message row. It is monotonic.
- Delivery is tracked per device through that device's acknowledged event cursor; the user-level "delivered" signal is emitted once, on the first device acknowledgement.

### 3.4 Multi-device behavior

- Every member's event log receives the event, including the sender's own user, so the sender's other devices see sent messages.
- The sending device deduplicates its own message by `message.id` and `client_message_id`.
- A read marker from one device propagates to the user's other devices as an event.
- Revoking a device invalidates its sessions and closes its connection; its event cursor stops advancing.

## 4. Architecture decision records

### ADR-001: Flutter for the first mobile UI

**Decision:** Use Flutter for Android and iOS UI, with Rust behind a narrow FFI boundary.
**Reasoning:** Mature cross-platform UI and tooling lets the project focus on Rust systems engineering without making mobile UI maturity the first major risk.
**Trade-offs:** Dart remains in the codebase; generated bridge code needs maintenance; some capabilities (secure storage, push) need Dart or native Kotlin/Swift integration.
**Revisit when:** A strong requirement for fully native UI appears or Flutter becomes a demonstrated limitation.

### ADR-002: Reusable Rust client crates

**Decision:** Put shared domain, protocol, sync, storage, and networking code in separate Rust crates. The bridge crate is a thin facade over them.
**Reasoning:** Reuse across mobile and future desktop; test core behavior without UI.
**Trade-offs:** Cross-platform abstractions can become over-generalized. Keep APIs small and platform-neutral. Create crates only when there is a second consumer or a clear dependency boundary.

### ADR-003: Axum + Tokio backend

**Decision:** Use Axum for HTTP/WebSocket transport and Tokio as the runtime.
**Reasoning:** Strong ecosystem fit, async I/O, composable middleware, shared language.
**Trade-offs:** Async Rust has a learning curve. Blocking work (password hashing, large serialization) must run on `spawn_blocking` or a dedicated pool, never on async worker threads.

### ADR-004: Modular monolith first

**Decision:** Deploy one backend application with internal domain modules.
**Reasoning:** Simpler transactions, debugging, deployment, and ownership.
**Trade-offs:** Requires disciplined boundaries: modules communicate through application-layer interfaces, not by reaching into each other's tables. Scale vertically and horizontally before extracting services.

### ADR-005: PostgreSQL as message source of truth

**Decision:** Persist accepted messages, per-user events, and outbox rows in PostgreSQL in a single transaction per send.
**Reasoning:** Durable transactions, constraints, indexing, reliable history queries.
**Trade-offs:** Database write capacity and connection pools become the scaling constraint; benchmark and tune before adding complexity. The send transaction takes a short row lock on the conversation counter and on each member's event counter (see ADR-014, ADR-015).

### ADR-006: At-least-once transport with idempotent effects

**Decision:** Assume delivery attempts repeat. Use stable client message IDs, unique constraints, acknowledgements, and deduplication.
**Idempotency rules:**
- Key is `(sender_id, client_message_id)`.
- Same key with same payload returns the original `message.accepted`.
- Same key with a different payload returns `idempotency_conflict` and stores nothing.
- Keys are retained as long as the message exists.
**Reasoning:** Exactly-once end to end is not achievable; idempotent persisted effects give effectively-once behavior within defined boundaries.
**Trade-offs:** Clients must preserve keys across restarts; consumers must tolerate duplicate events.

### ADR-007: Transactional outbox

**Decision:** Insert outbox rows in the same transaction as the message and user events. A publisher claims batches with `SELECT ... FOR UPDATE SKIP LOCKED`, publishes wake-ups and push jobs, then marks rows published.
**Reasoning:** Prevents the commit and the notification from becoming an unsafe dual write. Multiple publisher workers can run safely.
**Properties:**
- Outbox payloads are small pointers (user id, event head), not message bodies.
- Ordering across workers is not guaranteed and is not required, because consumers read data by cursor.
- Retries use backoff; a row exceeding the retry limit goes to a dead-letter state with an alert.
**Trade-offs:** Requires worker, retry policy, lag monitoring, and cleanup (published rows deleted after 7 days).

### ADR-008: Redis for ephemeral state

**Decision:** Use Redis for presence, wake-up pub/sub, rate limit counters, and (Phase 2) typing indicators. Never as an authoritative store.
**Presence design:**
- Key `presence:{user_id}:{device_id}` with TTL 60 seconds, refreshed by heartbeat.
- User is online if any device key exists.
- Presence changes are pushed only to counterparts who are currently connected; presence is never persisted.
**Reasoning:** These states are short-lived and reconstructable.
**Trade-offs:** Redis loss degrades presence and wake-up latency, but never correctness. Clients must not infer message loss from Redis state.

### ADR-009: Redis pub/sub wake-ups first, NATS JetStream later

**Decision:** Define a `WakeBus` interface. Ship with an in-process implementation, move to Redis pub/sub when a second backend instance is needed, and adopt NATS JetStream only when durable stream consumers or replay across multiple services are required.
**Reasoning:** The durable user event log already provides replay, so the bus only needs low-latency hints. This avoids operating a broker before there is a need.
**Trade-offs:** Redis pub/sub is fire-and-forget; the safety poll and reconnect sync are mandatory, not optional.
**Revisit when:** Multiple independent consumers (search, analytics, moderation) need durable ordered streams.

### ADR-010: Offline-first mobile data

**Decision:** Persist outgoing messages locally before submission. The local database is a cache of server state plus the pending-send queue.
**Rules:**
- Local DB is encrypted with SQLCipher; key generated on first run and kept in Keychain/Android Keystore (accessed via the Dart side and passed to the engine at init).
- Local migrations are forward-only, embedded, run at engine init inside a transaction before any other access, and tracked in `PRAGMA user_version`.
- If the on-disk schema is newer than the app understands, refuse to open and surface a clear error; never downgrade silently.
- If migration or corruption recovery fails, export the pending-send table, recreate the DB, and resync from the server. Pending messages must never be dropped by a migration.
- Every historical schema version has a fixture used in migration tests.
**Trade-offs:** Migration discipline and fixtures add work; the cache-rebuild escape hatch bounds the blast radius.

### ADR-011: Push notifications for background delivery

**Decision:** Use APNs and FCM for background wake-ups and alerts. Do not rely on a live WebSocket while suspended.
**Rules:**
- MVP payloads carry no message content: a generic "New message" alert plus a conversation identifier.
- Push is a hint; the client always syncs from the server.
- Invalid or expired tokens reported by providers are removed from `devices`.
**Reasoning:** iOS and Android control background execution. Silent pushes are throttled and unreliable on iOS, so visible alerts are the baseline.
**Trade-offs:** Generic alerts are less rich; richer previews require a notification service extension and are tied to the E2EE decision.

### ADR-012: No custom cryptographic protocol

**Decision:** Use established, audited cryptographic libraries and protocols only.
**Reasoning:** Protocol design is high risk and must not be improvised.
**Trade-offs:** Multi-device identity, key backup and recovery, device revocation, and interoperability add substantial complexity.

### ADR-013: E2EE posture (new)

**Decision:** The MVP is **not** end-to-end encrypted. It is **E2EE-ready**.
- Transport: TLS everywhere. Server storage: encrypted disks and encrypted backups. Device: SQLCipher.
- Messages are stored as `body bytea` plus `content_type`, so ciphertext can be dropped in later.
- The protocol envelope separates routing metadata (visible to the server) from the payload (opaque to protocol code).
- Push payloads contain no content.
- No server feature depends on reading message text (no server-side search, link previews, or content moderation in MVP).
- A `device_keys` table is added when E2EE work starts; device identity already exists.

**Reasoning:** E2EE changes the schema, protocol, push, search, multi-device sync, and backup story. Building it in the MVP would dominate the schedule, while retrofitting is cheap if these constraints are respected now.
**When E2EE starts:** evaluate audited implementations (for example libsignal or an MLS implementation such as OpenMLS), including licensing, and design multi-device key distribution and recovery before coding.
**Revisit when:** Privacy-first positioning is confirmed, or before any public (non-tester) release.
**Needs owner confirmation** (open question 3 in doc 01).

### ADR-014: Per-conversation sequence allocation (new)

**Decision:** Allocate `sequence_number` from a counter row: `UPDATE conversation_counters SET last_sequence = last_sequence + 1 WHERE conversation_id = $1 RETURNING last_sequence`, inside the send transaction.
**Reasoning:** `MAX()+1` races under concurrency; database sequences leave gaps and do not give per-conversation numbering. The row lock serializes senders per conversation, and a rollback also rolls back the increment, so committed messages remain gapless.
**Rules:**
- Look up the idempotency key first (fast path with no lock); on a unique violation from a race, roll back and return the existing message.
- Lock order is always: conversation counter, then member event counters sorted by `user_id`. This prevents deadlocks across conversations sharing users.
**Trade-offs:** One hot conversation serializes writes. Acceptable for 1:1; revisit for large groups.

### ADR-015: Per-user event log and cursor sync (new)

**Decision:** Maintain `user_events` with a per-user `event_seq` allocated from a per-user counter row in the same transaction as the message. Devices sync from a single cursor.
**Reasoning:** Per-conversation cursors make multi-device catch-up scale with the number of conversations. A global `BIGSERIAL` is unsafe for cursors because lower IDs can commit after higher ones are already read; per-user counters avoid that gap-visibility problem.
**Rules:**
- Event types: `message.new`, `message.delivered`, `message.read`, `conversation.created`, `message.deleted`.
- Events store pointers (message id, conversation id, sequence), not duplicated bodies.
- Events are pruned after 30 days; older cursors trigger `sync.reset_required`.
**Trade-offs:** Write amplification of one event row per member per action; cheap for 1:1.

### ADR-016: Receipts model (new)

**Decision:** As defined in section 3.3: delivery is device-acknowledged and surfaced at user level on the first acknowledgement; read is a monotonic per-user, per-conversation sequence cursor.
**Reasoning:** Per-message, per-device receipt rows create large write volume for little product value in 1:1 chat.
**Trade-offs:** No per-device "delivered to which phone" detail; can be added from device cursors if ever needed.

### ADR-017: WebSocket authentication and session revocation (new)

**Decision:**
- Mobile clients send `Authorization: Bearer <access token>` on the WebSocket upgrade request. Tokens are never placed in query strings. Browser or WebView clients (future desktop) obtain a single-use, 30-second WebSocket ticket over HTTPS and present it on upgrade.
- Access tokens last 15 minutes. Before expiry the client sends an in-band `auth.refresh` frame with a new token. The server allows a 30 second grace, then closes with code 4001.
- Refresh tokens are opaque, stored hashed, rotate on each use, and belong to a family. Reuse of a rotated token revokes the entire family.
- Revoking a device or session sets `revoked_at` and publishes a control message on `user:{id}`; gateways close matching connections with code 4002 immediately.
- If Redis is unavailable, revocation takes effect at the next token refresh (at most 15 minutes). This is an accepted, documented trade-off.
**Reasoning:** Header auth is simplest and safest for native clients; in-band refresh avoids reconnect storms at token expiry.

### ADR-018: Rust runtime ownership behind the bridge (new)

**Decision:** Exactly one Tokio runtime per process, owned behind a single `EngineRuntime` handle. The week 3 spike decides whether to use the runtime provided by flutter_rust_bridge or to own one; the choice is recorded here.
**Rules:**
- Mobile runtime uses a small, fixed worker count (start with 2).
- Every spawned task carries a `CancellationToken` and is tracked in a `JoinSet`.
- Engine lifecycle: `start(config)` is idempotent (Flutter hot restart); `pause()` closes the socket and flushes state when the app backgrounds; `resume()` reconnects and syncs; `shutdown()` cancels tasks and awaits them with a timeout.
- No panic may cross the FFI boundary; errors are typed and mapped to bridge-safe values.
- Bridge streams are bounded; slow Dart listeners get coalesced "changed" notifications, not unbounded queues.
- No blocking calls on runtime worker threads.
**Reasoning:** Runtime and lifecycle mistakes are the most common source of mobile Rust bugs (leaks, deadlocks, work after suspension).

### ADR-019: Data retention and deletion (new)

**Decision (proposed, confirm with product/legal):**

| Data | Retention |
|---|---|
| Messages | Until deleted by a participant or account deletion |
| Deleted messages | Body cleared and tombstoned; purged after 30 days |
| `user_events` | 30 days |
| Published outbox rows | 7 days |
| Revoked/expired sessions | 30 days |
| Backups | 35 days |
| Account deletion | User data hard-deleted within 30 days; counterpart history shows "deleted user" (open question 2) |

Scheduled retention jobs are idempotent, batched, and observable.

### ADR-020: Backup and disaster recovery targets (new)

**Decision:** RPO 5 minutes via continuous WAL archiving; RTO 1 hour for the MVP. Backups are encrypted and stored off the primary host. A restore drill is mandatory before release and repeated at least quarterly.
**Trade-offs:** Tight RPO needs reliable WAL archiving monitoring; relax targets only by explicit decision.

## 5. Tauri, GPUI, and Slint assessment

### Tauri 2

Rust backend with a web frontend in a system WebView; supports desktop and has Android/iOS targets. Suitable for a future desktop client or a mobile proof of concept, not the initial mobile foundation.

### GPUI

Rust UI framework associated with Zed. Interesting for learning GPU-oriented desktop UI. Not selected for production mobile; mobile maturity needs validation.

### Slint

Rust-friendly declarative UI framework with mobile targets. Worth a separate spike if a Rust-native UI becomes a major goal; validate accessibility, component ecosystem, platform behavior, and licensing first.

### Decision

Do not combine Flutter, Tauri, GPUI, and Slint in the first release. Flutter + Rust is the baseline. Tauri and Slint remain evaluation candidates; GPUI is a learning experiment.

## 6. Failure modes and expected behavior

| Failure | Expected behavior |
|---|---|
| Server crashes after commit, before ack | Client retries with same `client_message_id`; receives the original acceptance |
| Server crashes before commit | Nothing stored; client retry creates the message once |
| Outbox publisher crashes | Unpublished rows are picked up later; duplicate wake-ups are harmless |
| Redis down | Presence unavailable; wake-ups lost; safety poll and reconnect sync deliver; revocation delayed to next refresh |
| PostgreSQL down | Sends fail with retryable `unavailable`; readiness fails; clients keep queue and back off |
| Slow consumer | Bounded buffer overflows; connection closed with 4008; client reconnects and syncs |
| Duplicate or reordered events | Client rejects non-contiguous `event_seq` and resyncs; applying is idempotent |
| Client crash mid-apply | Cursor and events commit atomically; replay is safe |
| Push lost or delayed | Client syncs on open or foreground; push is never the source of truth |
| Rolling deploy | Server drains: stops accepting, closes with 4010, clients reconnect with jitter |
| Reconnect storm | Jittered exponential backoff on clients; connection and auth rate limits on server |
| Client clock skew | Server timestamps authoritative; client time used only for local pending ordering |
| Local DB newer than app | Open refused with clear error; no destructive action |

## 7. Important boundaries

- Do not share server authorization logic with untrusted clients.
- Share protocol definitions and appropriate domain types, not database repositories.
- Do not expose internal database models as public API contracts.
- Do not let a UI framework dictate backend domain design.
- Keep platform-specific push, secure key storage, and lifecycle adapters behind explicit interfaces.
- Treat server-side authorization as authoritative even if the client hides unavailable actions.
- Never log message bodies, tokens, or keys.
