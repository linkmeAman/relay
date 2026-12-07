# Relay: Technology Stack

**Status:** Proposed
**Version:** 0.2
**Date:** 7 December 2026

## Changes from v0.1

- Concrete protocol limits, error codes, close codes, heartbeat and backoff values.
- Data model rewritten with DDL, sequence allocation, per-user event log, and outbox claim query.
- Dedicated sections for security, data lifecycle, client engine runtime and storage, and CI/supply chain.
- Local database encryption (SQLCipher) and migration policy added.
- Attachments and typing moved to Phase 2.

## 1. Stack summary

| Area | Selected technology | Responsibility |
|---|---|---|
| Android/iOS UI | Flutter + Dart | Screens, navigation, UI state, accessibility, secure storage access |
| Rust/Dart integration | flutter_rust_bridge | Typed bridge between Flutter and Rust |
| Shared client engine | Rust | Domain operations, sync, protocol, local orchestration |
| Backend framework | Axum | HTTP APIs and WebSocket endpoints |
| Async runtime | Tokio | Tasks, I/O, timers, channels |
| Serialization | Serde | Typed serialization |
| Server database access | SQLx | Async PostgreSQL access, compile-time checked queries |
| Server database | PostgreSQL | Users, devices, conversations, messages, events, outbox |
| Client database | SQLite + SQLCipher | Encrypted local messages, pending queue, sync cursor |
| Cache / ephemeral / wake-ups | Redis | Presence, rate limit counters, pub/sub wake-ups |
| Event broker | NATS JetStream, later (ADR-009) | Durable multi-consumer streams, only if needed |
| Object storage | S3-compatible, Phase 2 | Attachments and media |
| Push | APNs + FCM | Background alerts and wake-ups |
| Observability | tracing + Prometheus + Grafana | Logs, metrics, dashboards |
| Testing | cargo test, testcontainers, proptest, k6, Toxiproxy | Correctness, failure and load testing |
| Containers | Docker Compose initially | Local infrastructure |
| CI/CD | GitHub Actions | Format, lint, tests, audits, builds, release |
| Desktop, later | Tauri 2 evaluation | Desktop shell using shared Rust crates |

## 2. Rust dependencies to evaluate

Use workspace-level dependency declarations and commit `Cargo.lock` for applications.

| Crate | Purpose |
|---|---|
| tokio, tokio-util | Runtime, utilities, `CancellationToken` |
| axum, tower, tower-http | HTTP, WebSocket, middleware |
| serde / serde_json | Serialization |
| sqlx | PostgreSQL access and server migrations (use offline query data in CI) |
| rusqlite (feature `bundled-sqlcipher`) | Client SQLite with SQLCipher; evaluate sqlx-sqlite alternative |
| rusqlite_migration or refinery | Client migrations; evaluate one |
| uuid (v7 feature) | Time-ordered identifiers |
| thiserror / anyhow | Typed library errors / application context |
| tracing / tracing-subscriber | Structured diagnostics |
| argon2 | Argon2id password hashing |
| jsonwebtoken or a PASETO crate | Short-lived signed access tokens; evaluate |
| governor / tower_governor | In-process rate limiting; Redis counters for cross-instance limits |
| redis (async) | Presence, pub/sub, counters |
| reqwest, rustls | Outbound HTTP (APNs/FCM), TLS |
| criterion, proptest | Benchmarks, property tests |
| testcontainers | Real PostgreSQL/Redis in integration tests |
| cargo-deny, cargo-audit | License, advisory, and source checks in CI |
| mockall or hand-written fakes | Test doubles where useful |
| flutter_rust_bridge | Flutter integration |

Add a crate only when a concrete feature requires it; review maintenance, license, advisories, and platform support (including Android/iOS builds).

## 3. Communication protocol

Start with versioned JSON WebSocket frames for debuggability. Consider binary encoding only after profiling shows JSON is a bottleneck. Routing metadata and payload are separate so payload can become opaque ciphertext later (ADR-013).

### Envelope

```json
{
  "version": 1,
  "type": "message.send",
  "request_id": "uuid",
  "payload": {
    "client_message_id": "uuid",
    "conversation_id": "uuid",
    "content_type": "text/plain",
    "body": "Hello"
  }
}
```

Server response:

```json
{
  "version": 1,
  "type": "message.accepted",
  "request_id": "uuid",
  "payload": {
    "message_id": "uuid",
    "conversation_id": "uuid",
    "sequence_number": 42,
    "created_at": "2026-12-07T10:00:00Z"
  }
}
```

Server-pushed sync event (no `request_id`):

```json
{
  "version": 1,
  "type": "event",
  "payload": {
    "event_seq": 1017,
    "event_type": "message.new",
    "conversation_id": "uuid",
    "message_id": "uuid",
    "sequence_number": 42
  }
}
```

### Frame types (MVP)

`auth.refresh`, `sync.hello`, `sync.caught_up`, `sync.reset_required`, `sync.ack`, `message.send`, `message.accepted`, `conversation.read`, `event`, `presence.update`, `error`, `ping`/`pong` (WebSocket-level).

### Limits (initial values, tune with data)

| Item | Limit |
|---|---|
| Max frame size | 64 KiB |
| Max message body | 8 KiB |
| Sync page size | 500 events |
| Per-connection outbound buffer | 256 frames |
| Active devices per user | 5 |
| Frames per connection | 50/s sustained, burst 100 |

### Versioning and compatibility

- Additive changes (new optional fields, new event types) do not bump `version`; clients ignore unknown fields and unknown event types.
- Breaking changes bump `version`; the server supports the current and previous version during a documented window.
- `sync.hello` carries the client version; unsupported versions get an `error` frame then close code 4003.
- Golden frame fixtures live in `docs/protocol/` and are asserted in tests on both client and server crates.

### Error codes

`error` frames carry `code`, `message`, `retryable`, and optionally `retry_after_ms`.

| Code | Retryable | Meaning |
|---|---|---|
| `invalid_frame` | No | Malformed or oversize frame |
| `unsupported_version` | No | Protocol version not supported |
| `unauthorized` | No | Missing/expired credentials |
| `forbidden` | No | Not a member of the conversation |
| `idempotency_conflict` | No | Same key, different payload |
| `rate_limited` | Yes | Slow down; `retry_after_ms` set |
| `unavailable` | Yes | Dependency down or draining |
| `internal` | Yes (bounded) | Unexpected server error |

### WebSocket close codes (private range)

| Code | Meaning | Client action |
|---|---|---|
| 4001 | Token expired/unauthorized | Refresh token, reconnect |
| 4002 | Session revoked | Sign out locally |
| 4003 | Protocol violation/unsupported version | Do not retry; prompt app update |
| 4008 | Slow consumer | Reconnect and sync |
| 4009 | Rate limited | Back off |
| 4010 | Server draining | Reconnect with jitter |

### Heartbeats, timeouts, reconnect

- Server sends WebSocket ping every 20 seconds; client treats 45 seconds without any frame as dead; server closes after 60 seconds idle.
- Client reconnect backoff: base 1 s, factor 2, cap 60 s, full jitter. Reset after 30 seconds of healthy connection.
- On resume from background, reconnect immediately (no backoff) once, then follow backoff.

### Backpressure

Each connection has a bounded outbound queue. Overflow closes the connection with 4008; the client resyncs from its cursor. Inbound frames beyond the rate limit receive `rate_limited`, then close with 4009 if abuse continues.

## 4. Server data model

IDs are UUIDv7. All timestamps are `timestamptz` assigned by the server.

```sql
CREATE TABLE users (
  id            uuid PRIMARY KEY,
  handle        text NOT NULL UNIQUE,
  password_hash text NOT NULL,
  created_at    timestamptz NOT NULL DEFAULT now(),
  deleted_at    timestamptz
);

CREATE TABLE user_event_counters (
  user_id        uuid PRIMARY KEY REFERENCES users(id),
  last_event_seq bigint NOT NULL DEFAULT 0
);

CREATE TABLE devices (
  id                   uuid PRIMARY KEY,
  user_id              uuid NOT NULL REFERENCES users(id),
  platform             text NOT NULL CHECK (platform IN ('android','ios')),
  push_provider        text,
  push_token           text,
  acked_event_seq      bigint NOT NULL DEFAULT 0,
  created_at           timestamptz NOT NULL DEFAULT now(),
  last_seen_at         timestamptz,
  revoked_at           timestamptz
);

CREATE TABLE sessions (
  id                 uuid PRIMARY KEY,
  device_id          uuid NOT NULL REFERENCES devices(id),
  family_id          uuid NOT NULL,
  refresh_token_hash bytea NOT NULL UNIQUE,
  expires_at         timestamptz NOT NULL,
  rotated_at         timestamptz,
  revoked_at         timestamptz
);

CREATE TABLE conversations (
  id         uuid PRIMARY KEY,
  kind       text NOT NULL CHECK (kind IN ('direct')),
  created_at timestamptz NOT NULL DEFAULT now()
);

CREATE TABLE conversation_counters (
  conversation_id uuid PRIMARY KEY REFERENCES conversations(id),
  last_sequence   bigint NOT NULL DEFAULT 0
);

CREATE TABLE conversation_members (
  conversation_id    uuid NOT NULL REFERENCES conversations(id),
  user_id            uuid NOT NULL REFERENCES users(id),
  last_read_sequence bigint NOT NULL DEFAULT 0,
  joined_at          timestamptz NOT NULL DEFAULT now(),
  PRIMARY KEY (conversation_id, user_id)
);
-- Direct conversations: also enforce one conversation per user pair
-- (store a canonical pair key on conversations and make it UNIQUE).

CREATE TABLE messages (
  id                uuid PRIMARY KEY,
  conversation_id   uuid NOT NULL REFERENCES conversations(id),
  sequence_number   bigint NOT NULL,
  sender_id         uuid NOT NULL REFERENCES users(id),
  sender_device_id  uuid NOT NULL REFERENCES devices(id),
  client_message_id uuid NOT NULL,
  content_type      text NOT NULL,
  body              bytea,            -- cleared on delete; ciphertext-ready
  created_at        timestamptz NOT NULL DEFAULT now(),
  deleted_at        timestamptz,
  UNIQUE (conversation_id, sequence_number),
  UNIQUE (sender_id, client_message_id)
);

CREATE TABLE user_events (
  user_id         uuid NOT NULL REFERENCES users(id),
  event_seq       bigint NOT NULL,
  event_type      text NOT NULL,
  conversation_id uuid,
  message_id      uuid,
  sequence_number bigint,
  created_at      timestamptz NOT NULL DEFAULT now(),
  PRIMARY KEY (user_id, event_seq)
);

CREATE TABLE outbox_events (
  id           bigserial PRIMARY KEY,
  topic        text NOT NULL,          -- 'wake' | 'push'
  user_id      uuid NOT NULL,
  payload      jsonb NOT NULL,
  attempts     int NOT NULL DEFAULT 0,
  next_attempt timestamptz NOT NULL DEFAULT now(),
  published_at timestamptz,
  dead         boolean NOT NULL DEFAULT false
);
CREATE INDEX outbox_pending ON outbox_events (next_attempt)
  WHERE published_at IS NULL AND NOT dead;
```

Attachment tables are added in Phase 2.

### Send transaction (outline)

```sql
-- Fast path, no lock: SELECT ... FROM messages
--   WHERE sender_id = $1 AND client_message_id = $2;
-- If found: compare payload, return original or idempotency_conflict.

BEGIN;
-- 1. Authorize: sender is a member of the conversation.
-- 2. Allocate the conversation sequence (row lock held until commit).
UPDATE conversation_counters
   SET last_sequence = last_sequence + 1
 WHERE conversation_id = $conv
RETURNING last_sequence;                 -- :seq

-- 3. Insert the message (a unique violation here means a concurrent
--    duplicate won the race: ROLLBACK, re-select, return original).
INSERT INTO messages (id, conversation_id, sequence_number, sender_id,
  sender_device_id, client_message_id, content_type, body)
VALUES (...);

-- 4. For each member user, ordered by user_id (deadlock avoidance):
UPDATE user_event_counters
   SET last_event_seq = last_event_seq + 1
 WHERE user_id = $u RETURNING last_event_seq;      -- :ev
INSERT INTO user_events (user_id, event_seq, event_type, conversation_id,
  message_id, sequence_number) VALUES ($u, :ev, 'message.new', ...);
INSERT INTO outbox_events (topic, user_id, payload)
VALUES ('wake', $u, jsonb_build_object('event_head', :ev)),
       ('push', $u, ...);   -- push rows only for users other than the sender
COMMIT;
```

Locks are taken in a fixed order: conversation counter first, then user counters sorted by `user_id`.

### Outbox claim query

```sql
BEGIN;
SELECT id, topic, user_id, payload
  FROM outbox_events
 WHERE published_at IS NULL AND NOT dead AND next_attempt <= now()
 ORDER BY id
 LIMIT 100
 FOR UPDATE SKIP LOCKED;
-- publish each; on success set published_at = now();
-- on failure attempts += 1, next_attempt = now() + backoff, dead = true after N.
COMMIT;
```

### Constraints and indexes

- `UNIQUE (sender_id, client_message_id)`: idempotency.
- `UNIQUE (conversation_id, sequence_number)`: ordering, also serves history queries (descending scan).
- Foreign keys for ownership and membership.
- Index supporting conversation list by latest activity and unread counts (`last_read_sequence` versus `last_sequence`).
- Cursor pagination for history: `WHERE conversation_id = $1 AND sequence_number < $cursor ORDER BY sequence_number DESC LIMIT $n`. No large OFFSET scans.
- Read marker update is monotonic: `last_read_sequence = GREATEST(last_read_sequence, $n)`.

## 5. Reliability and delivery semantics

- Acceptance means the server durably committed message, events, and outbox rows in one transaction.
- Delivery means a recipient device acknowledged an event cursor covering the message; surfaced once at user level.
- Read means the recipient user advanced `last_read_sequence`.
- Network sends and event deliveries may repeat; persisted effects are idempotent.
- Outbox publication is retryable and order-insensitive.
- Offline clients synchronize from the durable per-user event log; `sync.reset_required` covers expired cursors.
- Push notifications are never the source of truth.

## 6. Security

### Authentication and sessions

- Argon2id password hashing, tuned to roughly 100 to 250 ms on target hardware; hashing runs in `spawn_blocking`.
- Uniform responses for unknown user versus wrong password; constant-time comparisons.
- Access tokens: 15 minutes, signed, containing `user_id`, `device_id`, `session_id`. Refresh tokens: opaque, 30 days, hashed at rest, rotating with family reuse detection.
- WebSocket auth and in-band refresh per ADR-017.
- Device list and revoke endpoints; revoke closes live connections.
- Signing key rotation supported via key ids (`kid`) and documented in a runbook.

### Authorization

- Server-side membership check on every conversation operation, including sync and read markers.
- Authorization tests per operation (non-member, revoked device, deleted user).

### Rate limits (initial values)

| Scope | Limit |
|---|---|
| Login | 10 attempts per 15 min per (handle, IP), with increasing delay |
| Registration | 5 per hour per IP |
| `message.send` | Token bucket: burst 20, refill 5/s per user |
| WebSocket connects | 20 per minute per IP; max 5 active devices per user |
| Frames | 50/s sustained per connection |

### Data protection

- TLS everywhere; consider certificate pinning only after weighing rotation risk.
- Server disk and backups encrypted. SQLCipher on device, key in Keychain/Keystore.
- Push payloads contain no message content (ADR-011).
- Logs and traces never contain message bodies, tokens, push tokens, or keys; enforce with a redaction layer and tests.
- Secrets outside source control and mobile binaries; configuration validated at startup.
- Parameterized SQL only; payload size and type limits enforced before parsing where possible.

### Supply chain

`cargo deny` (licenses, banned crates, sources) and `cargo audit` in CI; pinned toolchain; lockfile committed; review new dependencies.

## 7. Data lifecycle

See ADR-019 and ADR-020 in doc 02 for retention and backup targets. Implementation requirements:

- Scheduled jobs (batched, idempotent, with metrics) for event pruning, outbox cleanup, tombstone purge, session cleanup.
- Account deletion workflow: revoke sessions, delete devices and tokens, mark user deleted, hard-delete per policy.
- WAL archiving monitored; alert on archive lag.
- Quarterly restore drill with measured RTO.

## 8. Client engine runtime and storage

### Runtime and lifecycle (ADR-018)

- Single runtime behind `EngineRuntime`; tasks cancellable and joined on shutdown.
- States: `Stopped → Starting → Online/Offline → Paused → Stopping`. `pause()` on background, `resume()` on foreground.
- No long-lived background WebSocket; rely on push (ADR-011).
- Bridge API is small and coarse-grained; UI queries SQLite for state.

### Local storage

- SQLCipher database; key generated on first run, stored via Dart-side secure storage (Keychain / Android Keystore) and passed to the engine at init.
- Tables: conversations, messages, pending_sends, sync_state (event cursor), settings.
- Migrations: forward-only, embedded, transactional, `PRAGMA user_version` (ADR-010). Tested from every historical fixture.
- Pending sends are never dropped by migrations or recovery.
- Local DB is a cache; recovery path is rebuild and resync.

## 9. Observability and performance measurement

### Metrics

Active WebSocket connections, memory per connection, CPU, message accept latency (p50/p95/p99), fan-out latency, DB query latency and pool saturation, outbox lag and attempts, dead-letter count, Redis latency, queue depth and slow-consumer count, reconnect rate, sync catch-up duration, rate-limit rejections, auth failures, mobile startup/battery/memory.

### Logging and tracing

Structured `tracing` logs with request, connection, and device ids; sampling for high-volume events; strict redaction.

### Alerts (initial)

Outbox lag above 30 s, dead-letter above 0, database pool saturation above 80 percent, WAL archive lag, error rate and p95 latency breaches, reconnect rate spikes.

### Tools

Criterion, k6, tokio-console, cargo flamegraph, Prometheus/Grafana, Toxiproxy for fault injection.

Performance targets must be tied to a documented test environment and workload. Do not claim capacity based on language choice alone.

## 10. CI/CD

- Rust: fmt, clippy (deny warnings), unit and integration tests (testcontainers), `cargo deny`, `cargo audit`, sqlx offline query check.
- Mobile: Flutter analyze, tests, Rust cross-compilation for Android and iOS, bridge codegen drift check.
- Migrations: apply to a fresh database and to the previous release schema in CI.
- Release: reproducible container build, staged deployment, rollback plan, smoke tests.
