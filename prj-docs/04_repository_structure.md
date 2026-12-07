# Relay: Repository Structure

**Status:** Proposed
**Version:** 0.2
**Date:** 7 December 2026

## Changes from v0.1

- Migrations have a single owner each: server Postgres migrations live in `relay-server`, client SQLite migrations live in `relay-storage`. The top-level `migrations/` directory is removed.
- `relay-storage` is explicitly client-only (SQLite/SQLCipher). Server Postgres access stays in `relay-server/infrastructure`.
- Added `relay-bridge` (Rust side of flutter_rust_bridge) and a rule separating generated from handwritten code.
- Added a `sync` server module, push adapters, `deny.toml`, SQLx offline data, ADR files, and protocol golden fixtures.
- Creation order reorganized around the risk spikes in doc 01.

## 1. Proposed monorepo

```text
relay/
├── Cargo.toml                    # workspace, shared dependency versions
├── Cargo.lock
├── rust-toolchain.toml
├── deny.toml                     # cargo-deny policy
├── .gitignore
├── README.md
│
├── apps/
│   ├── mobile/
│   │   ├── lib/
│   │   │   ├── app/
│   │   │   ├── core/
│   │   │   ├── features/
│   │   │   │   ├── auth/
│   │   │   │   ├── conversations/
│   │   │   │   ├── chat/
│   │   │   │   ├── devices/       # list and revoke devices
│   │   │   │   ├── profile/
│   │   │   │   └── settings/
│   │   │   ├── bridge/
│   │   │   │   └── generated/     # generated Dart bindings only
│   │   │   ├── services/          # secure storage, push registration, lifecycle
│   │   │   └── main.dart
│   │   ├── android/
│   │   ├── ios/
│   │   ├── test/
│   │   └── pubspec.yaml
│   │
│   └── desktop/                   # Future Tauri application
│
├── crates/
│   ├── relay-domain/
│   │   └── src/ (user.rs, device.rs, conversation.rs, message.rs, lib.rs)
│   │
│   ├── relay-protocol/
│   │   └── src/ (command.rs, event.rs, envelope.rs, error.rs, version.rs, lib.rs)
│   │
│   ├── relay-core/
│   │   └── src/ (client.rs, runtime.rs, message_service.rs,
│   │            conversation_service.rs, lib.rs)
│   │
│   ├── relay-storage/             # CLIENT SQLite/SQLCipher only
│   │   ├── migrations/            # sole owner of client schema migrations
│   │   └── src/ (sqlite/, repositories/, lib.rs)
│   │
│   ├── relay-sync/
│   │   └── src/ (outbox.rs, cursor.rs, reconciliation.rs, lib.rs)
│   │
│   ├── relay-network/
│   │   └── src/ (websocket.rs, reconnect.rs, heartbeat.rs, lib.rs)
│   │
│   ├── relay-bridge/              # thin facade exposed to Dart
│   │   └── src/
│   │       ├── api.rs             # handwritten, narrow, stable API
│   │       ├── frb_generated.rs   # generated, never edited
│   │       └── lib.rs
│   │
│   ├── relay-crypto/              # created only when needed (E2EE phase)
│   │   └── src/ (identity.rs, key_store.rs, lib.rs)
│   │
│   └── relay-observability/
│       └── src/
│
├── server/
│   └── relay-server/
│       ├── Cargo.toml
│       ├── migrations/            # sole owner of PostgreSQL migrations
│       ├── .sqlx/                 # SQLx offline query metadata (committed)
│       ├── src/
│       │   ├── main.rs
│       │   ├── bootstrap.rs
│       │   ├── config/
│       │   ├── transport/
│       │   │   ├── http/
│       │   │   └── websocket/     # connection lifecycle, wake-up subscription
│       │   ├── modules/
│       │   │   ├── auth/          # tokens, sessions, revocation
│       │   │   ├── users/
│       │   │   ├── devices/
│       │   │   ├── conversations/
│       │   │   ├── messaging/     # send transaction, idempotency, sequencing
│       │   │   ├── sync/          # user event log, cursors, reset
│       │   │   ├── presence/
│       │   │   ├── receipts/      # delivered and read cursors
│       │   │   └── retention/     # scheduled pruning and deletion jobs
│       │   ├── infrastructure/
│       │   │   ├── postgres/
│       │   │   ├── redis/         # presence, pub/sub WakeBus, rate limits
│       │   │   ├── outbox/        # claim, publish, retry, dead letter
│       │   │   ├── push/          # apns/, fcm/
│       │   │   └── object_storage/   # Phase 2
│       │   └── observability/
│       └── tests/
│
├── infrastructure/
│   ├── docker/
│   │   └── docker-compose.yml
│   ├── monitoring/
│   │   ├── prometheus/
│   │   └── grafana/
│   └── deployment/
│
├── scripts/
│   ├── dev.sh
│   ├── test.sh
│   └── load-test/                 # k6 scripts
│
├── docs/
│   ├── 01-project-plan.md
│   ├── 02-architecture-and-decisions.md
│   ├── 03-technology-stack.md
│   ├── 04-repository-structure.md
│   ├── adr/                       # one file per ADR once accepted
│   ├── api/
│   ├── protocol/                  # spec plus golden frame fixtures
│   └── runbooks/
│
└── .github/
    └── workflows/
        ├── rust-ci.yml
        ├── mobile-ci.yml
        └── audit.yml              # scheduled cargo audit/deny
```

## 2. Dependency direction

Keep dependencies pointing inward toward domain rules.

```text
Transport / UI
      |
      v
Application services
      |
      v
Domain types and rules

Infrastructure adapters implement
interfaces required by application services.
```

- The domain crate must not depend on Axum, SQLx, Redis, Flutter, Tauri, or any I/O crate.
- The protocol crate defines wire contracts and must not expose database models.
- The mobile engine may depend on domain, protocol, storage, sync, and network crates. `relay-bridge` depends on `relay-core` only.
- The server may depend on domain and protocol crates plus its own adapters. It must not depend on `relay-storage`, `relay-sync`, `relay-network`, or `relay-bridge`.
- CI enforces these rules (for example with `cargo deny` bans and a `cargo tree` check) so boundaries do not erode silently.

## 3. Crate responsibilities

### relay-domain

Platform-neutral entities, value objects, invariants, and domain errors. No transport or database dependencies.

### relay-protocol

Versioned commands, events, envelopes, acknowledgements, error codes, close codes, and serialization. Treat protocol evolution as a compatibility concern. Owns the golden fixtures consumed by client and server tests.

### relay-core

Client-side application orchestration and the `EngineRuntime` (ADR-018). Coordinates storage, networking, and sync through interfaces. Owns the engine lifecycle: start, pause, resume, shutdown.

### relay-storage

Client SQLite/SQLCipher implementation: local messages, pending sends, sync cursor, and migrations. Platform-specific key handling stays behind an adapter (the key is supplied by the app at init). Not used by the server.

### relay-sync

Pending-send queue, retry policy, cursor advancement, gap detection, reset handling, reconciliation, and duplicate event handling. The sync state machine is covered by property-based tests.

### relay-network

WebSocket lifecycle, auth refresh, heartbeat, reconnect with jittered backoff, cancellation, and backpressure. Does not own UI state.

### relay-bridge

The only crate that knows about flutter_rust_bridge. Exposes a small, coarse-grained, stable API. Generated files are never edited by hand and are regenerated in CI to detect drift.

### relay-crypto

A narrow boundary around vetted cryptographic implementations. Created when E2EE work starts (ADR-013); the SQLCipher key is handled by app-level secure storage until then. Never create custom primitives.

### relay-observability

Shared diagnostic types, redaction helpers, and instrumentation. Never logs message contents, credentials, tokens, or private keys.

### relay-server

Axum application: authentication, authorization, PostgreSQL repositories, send transaction, user event log, outbox publisher, Redis integration, push adapters, retention jobs, and operational endpoints (`/healthz`, `/readyz`, `/metrics`).

## 4. Structure rules

1. Avoid circular crate dependencies.
2. Keep `lib.rs` exports intentional and small.
3. Do not create a crate for every trivial helper; split a crate only when a second consumer or a dependency boundary justifies it.
4. Keep server-only authorization and secrets on the server.
5. Do not share SQL repositories between server and mobile.
6. Keep protocol types separate from persistence models.
7. Each schema has exactly one migration owner: server Postgres in `relay-server/migrations`, client SQLite in `relay-storage/migrations`.
8. Add integration tests at crate boundaries; server integration tests use real PostgreSQL and Redis via containers.
9. Document public APIs and non-obvious concurrency invariants (lock ordering, cancellation, ownership of tasks).
10. Keep generated bridge code clearly separated from handwritten code and verify it in CI.
11. Commit protocol golden fixtures and treat changes to them as compatibility events.
12. Record accepted decisions as files in `docs/adr/`; docs 01 to 04 are the overview.
13. Revisit crate boundaries when real usage reveals friction.

## 5. Suggested initial creation order

Start with a smaller workspace and grow it as features arrive:

1. Workspace skeleton, CI, `deny.toml` (week 0)
2. `relay-domain`
3. `relay-protocol`
4. `relay-server` (Postgres access and migrations live here initially)
5. Bridge, build, and push spikes in throwaway branches (week 3), then `relay-bridge` and `relay-core` skeletons
6. `relay-storage` (client SQLite/SQLCipher)
7. `relay-sync`
8. `relay-network`
9. Flutter application and generated bridge
10. `relay-observability` when shared helpers exist in both client and server
11. `relay-crypto` only when E2EE work begins

Do not create every module as an empty abstraction before its first use. The tree above is the intended destination, not a requirement to scaffold every folder on day one.
