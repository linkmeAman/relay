# Architecture rules

**Scope:** Layer responsibilities, dependency boundaries, server modules, client integration and architecture evolution across Relay.

## Layer differentiation

| Layer | Responsibility | May depend on | Must not |
|---|---|---|---|
| Presentation (Flutter) | Render state and handle interaction | App, core, feature application and platform interfaces | Implement domain rules or import feature data, bridge or services from presentation |
| Bridge facade | Expose a small, coarse engine API | relay-core | Expose server or persistence internals |
| Client application (relay-core) | Orchestrate engine lifecycle and adapters | Domain, protocol, sync, storage, network, observability | Depend on server infrastructure |
| Client domain services (relay-sync) | Sans-I/O synchronization state machine and ports | Domain, protocol, observability | Perform I/O or depend on adapters |
| Domain (relay-domain) | Entities, invariants and domain errors | No internal crates | Depend on I/O |
| Protocol (relay-protocol) | Wire contracts and fixtures | Domain | Expose persistence models |
| Client adapters (relay-storage, relay-network) | SQLite persistence and network transport | Domain and observability; network also protocol | Depend on server infrastructure or relay-sync |
| Server transport | HTTP and WebSocket entry points | Module facades | Access module internals directly |
| Server application (module services) | Module use cases | Domain and module ports | Depend directly on infrastructure adapters |
| Server ports | Traits for module needs | Domain and module types | Depend on concrete adapters |
| Server adapters (infrastructure) | Implement ports for PostgreSQL, Redis, outbox and push | Module ports and technology libraries | Write another module's tables directly |
| Composition roots | Wire implementations into services | Services and adapters | Use global singletons other than metrics registry |

## Crate dependency matrix

Internal dependencies not listed are forbidden. External examples are non-exhaustive; exclusive ownership and the test-only exception are specified below.

| Crate | May depend on (internal) | Forbidden external crates (examples, non-exhaustive) |
|---|---|---|
| relay-domain | none | tokio, axum, tower, sqlx, redis, rusqlite, reqwest, tokio-tungstenite, flutter_rust_bridge, tauri |
| relay-protocol | relay-domain | same as relay-domain |
| relay-observability | none | axum, sqlx, rusqlite, redis, flutter_rust_bridge |
| relay-storage (client) | relay-domain, relay-observability | axum, sqlx, redis, tokio-tungstenite, flutter_rust_bridge |
| relay-sync (sans-I/O state machine) | relay-domain, relay-protocol, relay-observability | tokio, rusqlite, sqlx, tokio-tungstenite, axum, flutter_rust_bridge |
| relay-network | relay-domain, relay-protocol, relay-observability | rusqlite, sqlx, axum, flutter_rust_bridge |
| relay-core | relay-domain, relay-protocol, relay-storage, relay-sync, relay-network, relay-observability | axum, sqlx, redis, flutter_rust_bridge |
| relay-bridge | relay-core only | axum, sqlx, redis, rusqlite (direct) |
| relay-crypto (E2EE phase only) | relay-domain | axum, sqlx, flutter_rust_bridge |
| relay-server | relay-domain, relay-protocol, relay-observability | rusqlite, flutter_rust_bridge, relay-storage/sync/network/core/bridge (internal) |
| relay-cli | relay-domain, relay-protocol, relay-network | relay-server, relay-storage, relay-sync, relay-core, relay-bridge, axum, tower-http, sqlx, redis, rusqlite, reqwest, tokio-tungstenite, flutter_rust_bridge |

## Dependency direction

### ARC-001 — Domain crate has no I/O dependencies
- **Level:** MUST NOT
- **Rule:** `relay-domain` MUST NOT depend on tokio, axum, sqlx, redis, rusqlite, reqwest, flutter_rust_bridge, or tauri.
- **Why:** Keeps domain rules testable without I/O and reusable by every client.
- **Source:** doc 04 §2; ADR-004
- **Enforced by:** ci:check_architecture.py; ci:cargo-deny
- **Gate:** G0

### ARC-002 — Domain dependency boundary
- **Level:** MUST NOT
- **Rule:** `relay-domain` MUST NOT depend on any internal crate or any I/O crate, including tower and tokio-tungstenite.
- **Why:** Domain remains platform-neutral.
- **Source:** doc 04 §2; GOV
- **Enforced by:** ci:check_architecture.py
- **Gate:** G0

### ARC-003 — relay-protocol dependency boundary
- **Level:** MUST
- **Rule:** `relay-protocol` MUST limit its internal dependencies to relay-domain; it MUST NOT depend on tokio, axum, tower, sqlx, redis, rusqlite, reqwest, tokio-tungstenite, flutter_rust_bridge and tauri.
- **Why:** Keeps dependencies within the settled crate boundary.
- **Source:** doc 04 §2; GOV
- **Enforced by:** ci:check_architecture.py
- **Gate:** G0

### ARC-004 — relay-observability dependency boundary
- **Level:** MUST
- **Rule:** `relay-observability` MUST limit its internal dependencies to no internal crates; it MUST NOT depend on axum, sqlx, rusqlite, redis and flutter_rust_bridge.
- **Why:** Keeps dependencies within the settled crate boundary.
- **Source:** doc 04 §2; GOV
- **Enforced by:** ci:check_architecture.py
- **Gate:** G0

### ARC-005 — relay-storage dependency boundary
- **Level:** MUST
- **Rule:** `relay-storage` MUST limit its internal dependencies to relay-domain and relay-observability; it MUST NOT depend on axum, sqlx, redis, tokio-tungstenite and flutter_rust_bridge.
- **Why:** Keeps dependencies within the settled crate boundary.
- **Source:** doc 04 §2; GOV
- **Enforced by:** ci:check_architecture.py
- **Gate:** G0

### ARC-006 — relay-sync dependency boundary
- **Level:** MUST
- **Rule:** `relay-sync` MUST limit its internal dependencies to relay-domain, relay-protocol and relay-observability; it MUST NOT depend on tokio, rusqlite, sqlx, tokio-tungstenite, axum and flutter_rust_bridge.
- **Why:** Keeps dependencies within the settled crate boundary.
- **Source:** doc 04 §2; GOV
- **Enforced by:** ci:check_architecture.py
- **Gate:** G0

### ARC-007 — relay-network dependency boundary
- **Level:** MUST
- **Rule:** `relay-network` MUST limit its internal dependencies to relay-domain, relay-protocol and relay-observability; it MUST NOT depend on rusqlite, sqlx, axum and flutter_rust_bridge.
- **Why:** Keeps dependencies within the settled crate boundary.
- **Source:** doc 04 §2; GOV
- **Enforced by:** ci:check_architecture.py
- **Gate:** G0

### ARC-008 — relay-core dependency boundary
- **Level:** MUST
- **Rule:** `relay-core` MUST limit its internal dependencies to relay-domain, relay-protocol, relay-storage, relay-sync, relay-network and relay-observability; it MUST NOT depend on axum, sqlx, redis and flutter_rust_bridge.
- **Why:** Keeps dependencies within the settled crate boundary.
- **Source:** doc 04 §2; GOV
- **Enforced by:** ci:check_architecture.py
- **Gate:** G0

### ARC-009 — relay-bridge dependency boundary
- **Level:** MUST
- **Rule:** `relay-bridge` MUST limit its internal dependencies to relay-core only; it MUST NOT depend on axum, sqlx, redis and direct rusqlite.
- **Why:** Keeps dependencies within the settled crate boundary.
- **Source:** doc 04 §2; GOV
- **Enforced by:** ci:check_architecture.py
- **Gate:** G0

### ARC-010 — relay-crypto dependency boundary
- **Level:** MUST
- **Rule:** `relay-crypto` MUST limit its internal dependencies to relay-domain; it MUST NOT depend on axum, sqlx and flutter_rust_bridge.
- **Why:** Keeps dependencies within the settled crate boundary.
- **Source:** doc 04 §2; GOV
- **Enforced by:** ci:check_architecture.py
- **Gate:** G0

### ARC-011 — relay-server dependency boundary
- **Level:** MUST
- **Rule:** `relay-server` MUST limit its internal dependencies to relay-domain, relay-protocol and relay-observability; it MUST NOT depend on rusqlite, flutter_rust_bridge and internal relay-storage, relay-sync, relay-network, relay-core and relay-bridge.
- **Why:** Keeps dependencies within the settled crate boundary.
- **Source:** doc 04 §2; GOV
- **Enforced by:** ci:check_architecture.py
- **Gate:** G0

### ARC-012 — Inward dependencies
- **Level:** MUST
- **Rule:** Transport and UI MUST call application services, which MUST depend inward on domain rules; infrastructure adapters MUST implement required ports.
- **Why:** Separates policy from I/O.
- **Source:** doc 04 §2; ADR-004
- **Enforced by:** review:Do dependencies point inward and do adapters implement ports?
- **Gate:** G0

### ARC-013 — Server library ownership
- **Level:** MUST
- **Rule:** Only `relay-server` MUST use axum, tower-http, sqlx or redis as production dependencies, and `reqwest` production usage MUST be limited exclusively to `relay-server` (server outbound HTTP) and `relay-network` (client HTTP with `rustls`, no default features).
- **Why:** Keeps server technology at its boundary while confining client HTTP transport to `relay-network`.
- **Source:** GOV; ADR-025
- **Enforced by:** ci:check_architecture.py; ci:cargo-deny
- **Gate:** G0

### ARC-014 — Client library ownership
- **Level:** MUST
- **Rule:** Only `relay-storage` MUST use rusqlite, only `relay-bridge` MUST use flutter_rust_bridge, and among client crates only `relay-network` MUST use tokio-tungstenite and `reqwest` (`default-features = false`, `rustls`) as production dependencies. OpenSSL/openssl-sys MUST NOT appear as a production dependency except as the SQLCipher crypto-provider build dependency of `relay-storage` on Android (ADR-026); network TLS remains rustls-only.
- **Why:** Keeps client technology in its owning adapter and constrains the Android SQLCipher crypto-provider exception.
- **Source:** GOV; ADR-025; ADR-026
- **Enforced by:** ci:check_architecture.py; ci:cargo-deny
- **Gate:** G0

### ARC-015 — Cycles and test dependencies
- **Level:** MUST NOT
- **Rule:** Crate dependencies MUST NOT form cycles, including dev-dependencies; test-only dev-dependencies MAY bypass external bans but MUST obey the internal matrix.
- **Why:** Tests cannot disguise an internal cycle.
- **Source:** doc 04 §4; GOV
- **Enforced by:** ci:check_architecture.py
- **Gate:** G0

## Crate creation

### ARC-016 — Crate justification
- **Level:** MUST
- **Rule:** A new crate MUST have a second consumer or a clear dependency boundary, and an Accepted ADR before code builds on the change; see 01_decision_governance.md, DEC rules.
- **Why:** Avoids unnecessary crates and records architectural changes.
- **Source:** doc 04 §4; GOV
- **Enforced by:** review:Does the crate have a second consumer or boundary and an Accepted ADR?
- **Gate:** G0

### ARC-017 — Creation order
- **Level:** MUST
- **Rule:** The workspace MUST follow the incremental creation order: skeleton and CI, domain, protocol, server, `relay-network` and `apps/cli` (`relay-cli`) alongside Increment 1, then spikes, `relay-bridge`, `relay-core`, `relay-storage`, `relay-sync`, Flutter, shared observability, and finally E2EE crypto.
- **Why:** Grows the workspace around actual use while enabling end-to-end Increment 1 CLI validation.
- **Source:** doc 04 §5; ADR-025
- **Enforced by:** review:Does the creation sequence follow the settled incremental order?
- **Gate:** G0

### ARC-018 — Deferred crates
- **Level:** MUST NOT
- **Rule:** `relay-crypto` MUST NOT be created before E2EE work begins, and `relay-observability` MUST NOT be created before shared helpers are needed by both client and server.
- **Why:** Avoids unused abstractions.
- **Source:** doc 04 §5
- **Enforced by:** review:Are both deferred crates justified by their triggers?
- **Gate:** G0

## Server modular monolith

### ARC-019 — Module layout
- **Level:** MUST
- **Rule:** Each `server/relay-server/src/modules/<module>/` MUST contain `mod.rs`, `service.rs`, `ports.rs`, `model.rs` and `error.rs`, respectively for facade, use cases, required traits, types and a thiserror enum.
- **Why:** Makes module responsibilities visible.
- **Source:** ADR-004; GOV
- **Enforced by:** review:Does each module follow the prescribed layout and responsibilities?
- **Gate:** G2

### ARC-020 — Public facade
- **Level:** MUST
- **Rule:** A module facade MUST re-export only its service and public types; transport and other modules MUST access it through that facade.
- **Why:** Prevents coupling to module internals.
- **Source:** ADR-004; GOV
- **Enforced by:** review:Do callers use only module facades and are exports limited to service and public types?
- **Gate:** G2

### ARC-021 — Infrastructure and transport
- **Level:** MUST
- **Rule:** Adapters MUST implement module ports under `src/infrastructure/<tech>/`; HTTP and WebSocket transport under `src/transport/` MUST call module facades only.
- **Why:** Keeps transport and adapters outside module use cases.
- **Source:** ADR-004; GOV
- **Enforced by:** review:Are adapters and transport placed and connected as specified?
- **Gate:** G2

### ARC-022 — Table ownership
- **Level:** MUST
- **Rule:** Table writes MUST belong to their owners: users to users; devices, including `push_generation`, to devices; sessions to auth; conversations, conversation_counters, conversation_members, contact_stops and chat_reports to conversations; messages to messaging; user_events and user_event_counters to sync; outbox_events, push_attempts and push_delivery_control to infrastructure/outbox; taste_adult_answers, taste_memberships, taste_cards, taste_answers, taste_answer_revisions, taste_rounds, taste_round_snapshot, taste_waits, taste_introductions, taste_introduction_sides, taste_introduction_scores, taste_introduction_likes, taste_matches and taste_reports to taste.
- **Why:** Gives every table a single owner.
- **Source:** ADR-004; GOV
- **Enforced by:** review:Does each table write belong to its owner or the stated receipts exception?
- **Gate:** G2

### ARC-023 — Receipts exception
- **Level:** MUST
- **Rule:** Receipts MAY update `conversation_members.last_read_sequence` but MUST NOT write other conversations-owned columns or tables.
- **Why:** Limits the cross-module exception.
- **Source:** ADR-016; GOV
- **Enforced by:** review:Are receipts writes limited to the stated column?
- **Gate:** G3

### ARC-024 — Transactional cross-module writes
- **Level:** MUST
- **Rule:** Cross-module writes in the send transaction MUST use the owning module port with a transaction handle, never raw SQL into another module’s tables.
- **Why:** Preserves ownership and the atomic send transaction.
- **Source:** ADR-005; GOV
- **Enforced by:** review:Do send transaction cross-module writes use owner ports with the same transaction handle?
- **Gate:** G3

### ARC-025 — Server composition
- **Level:** MUST
- **Rule:** `src/bootstrap.rs` MUST be the only server composition root wiring adapters into services; global singletons MUST NOT exist except the metrics registry.
- **Why:** Keeps wiring explicit and testable.
- **Source:** ADR-004; GOV
- **Enforced by:** review:Is all server wiring in bootstrap and is metrics the only global singleton?
- **Gate:** G2

## Protocol vs persistence

### ARC-026 — Protocol models
- **Level:** MUST NOT
- **Rule:** API and protocol types MUST NOT expose database models; persistence models MUST remain separate from wire contracts.
- **Why:** Preserves independent wire and storage evolution.
- **Source:** doc 04 §2; doc 04 §4
- **Enforced by:** review:Are API types distinct from persistence models?
- **Gate:** G0

### ARC-027 — Repository and authorization boundaries
- **Level:** MUST NOT
- **Rule:** Server and mobile MUST NOT share SQL repositories, and server authorization logic MUST NOT be shared with clients.
- **Why:** Keeps storage implementations separate and authorization authoritative on the server.
- **Source:** doc 04 §4; doc 02 §7
- **Enforced by:** review:Are repositories separate and server authorization absent from clients?
- **Gate:** G2

## Client engine boundaries

### ARC-028 — Sync ports
- **Level:** MUST
- **Rule:** `relay-sync` MUST define persistence and transport ports without I/O; `relay-core` MUST implement those ports using `relay-storage` and `relay-network`.
- **Why:** Keeps the state machine deterministic and adapters replaceable.
- **Source:** doc 04 §3; GOV
- **Enforced by:** review:Are sync ports sans-I/O and implemented in relay-core using the client adapters?
- **Gate:** G5

### ARC-029 — Client state source
- **Level:** MUST
- **Rule:** The engine MUST write UI state to SQLite and emit lightweight changed notifications through a bounded bridge stream; data repositories MUST re-query and providers MUST rebuild. As an exception, a running Arena game stays in memory (ADR-085), and Arena's stars, cup, figure and settings are one small private file (ADR-086).
- **Why:** Avoids duplicated authoritative UI state across the bridge.
- **Source:** doc 02 §2; GOV; ADR-085; ADR-086
- **Enforced by:** review:Does the UI re-query SQLite through the repository after bounded notifications?
- **Gate:** G5

### ARC-030 — Bridge API
- **Level:** MUST
- **Rule:** `relay-bridge` MUST expose a small, coarse-grained stable facade over `relay-core` rather than storage or network internals.
- **Why:** Limits cross-language coupling.
- **Source:** doc 04 §3
- **Enforced by:** review:Is the bridge API coarse and limited to the core facade?
- **Gate:** G5

## Flutter app boundary

### ARC-031 — Flutter responsibilities
- **Level:** MUST NOT
- **Rule:** Flutter MUST NOT implement domain rules such as ordering, deduplication, receipts or sync; see 07_ui_structure.md, UIA rules for layer details.
- **Why:** Keeps shared behavior in the Rust engine.
- **Source:** ADR-002; GOV
- **Enforced by:** review:Are domain rules absent from Flutter?
- **Gate:** G6

### ARC-032 — Flutter layers
- **Level:** MUST
- **Rule:** Flutter MUST use feature presentation and application layers, feature data repositories for bridge access, core shared UI and platform services behind interfaces; see 07_ui_structure.md, UIA rules.
- **Why:** Keeps UI, bridge and platform responsibilities distinct.
- **Source:** ADR-021; GOV
- **Enforced by:** review:Do Flutter layers and bridge access follow the UIA rules?
- **Gate:** G6

## WakeBus and outbox

### ARC-033 — WakeBus implementations
- **Level:** MUST
- **Rule:** The `WakeBus` trait MUST start with an in-process implementation and move to Redis pub/sub when a second backend instance is needed.
- **Why:** Keeps wake-up delivery replaceable.
- **Source:** ADR-009
- **Enforced by:** review:Does WakeBus provide the prescribed implementation for the deployed instance count?
- **Gate:** G3

### ARC-034 — NATS trigger
- **Level:** MUST NOT
- **Rule:** NATS JetStream MUST NOT be adopted unless durable stream consumers or replay across multiple services are required.
- **Why:** Defers durable streaming until its stated trigger.
- **Source:** ADR-009
- **Enforced by:** review:Is the ADR-009 trigger satisfied before NATS adoption?
- **Gate:** G3

### ARC-035 — Wake-ups and outbox payloads
- **Level:** MUST
- **Rule:** Wake-ups MUST be treated as hints; outbox events MUST carry pointers rather than message bodies, with PostgreSQL authoritative.
- **Why:** Makes missed notifications recoverable without duplicating message content.
- **Source:** doc 02 §2; ADR-005; ADR-007
- **Enforced by:** review:Are wake-ups hints and do outbox events carry pointers rather than bodies?
- **Gate:** G3

### ARC-036 — Redis authority
- **Level:** MUST NOT
- **Rule:** Redis MUST NOT be authoritative for messages or durable state; `/readyz` MUST depend on PostgreSQL only, with Redis failure reported as degraded via metric and alert.
- **Why:** Allows recovery when ephemeral Redis state is unavailable.
- **Source:** ADR-049; GOV
- **Enforced by:** review:Is readiness independent of Redis and is Redis degradation observable?
- **Gate:** G3

## Migration ownership

### ARC-037 — Schema owners
- **Level:** MUST
- **Rule:** PostgreSQL migrations MUST live only in `relay-server/migrations` and client SQLite migrations only in `relay-storage/migrations`.
- **Why:** Gives each schema one migration owner.
- **Source:** doc 04 §4
- **Enforced by:** review:Does each schema have exactly its designated migration owner?
- **Gate:** G0

## Generated code separation

### ARC-038 — Bridge generation
- **Level:** MUST
- **Rule:** Generated bridge code MUST be separate from handwritten code, MUST NOT be edited by hand, and MUST be regenerated in CI to detect drift.
- **Why:** Keeps generated bindings reproducible.
- **Source:** doc 04 §3; doc 04 §4
- **Enforced by:** ci:bridge-generation; review:Are generated and handwritten bridge files separate?
- **Gate:** G5

## Public API surface

### ARC-039 — Crate exports
- **Level:** MUST
- **Rule:** Each crate MUST keep `lib.rs` exports intentional and small and use `pub(crate)` by default for implementation details.
- **Why:** Reduces accidental coupling.
- **Source:** doc 04 §4; GOV
- **Enforced by:** review:Are public exports intentional and are implementation details crate-private by default?
- **Gate:** G0

## Naming conventions

### ARC-040 — Crate and Rust names
- **Level:** MUST
- **Rule:** Crate names MUST use `relay-<area>` kebab-case and Rust module names MUST use snake_case.
- **Why:** Makes boundaries discoverable.
- **Source:** GOV
- **Enforced by:** review:Do crate and Rust module names follow the convention?
- **Gate:** G0

### ARC-041 — Dart names and public types
- **Level:** MUST
- **Rule:** Dart file names MUST use snake_case; files SHOULD contain one public type where practical.
- **Why:** Makes types and files easier to locate.
- **Source:** GOV
- **Enforced by:** review:Are Dart file names snake_case and deviations from one public type explained?
- **Gate:** G6

## Revisit boundaries

### ARC-042 — Review friction
- **Level:** MUST
- **Rule:** When real usage reveals crate-boundary friction, the affected change MUST document the friction and review whether the boundary should change.
- **Why:** Keeps boundaries grounded in actual use.
- **Source:** doc 04 §4
- **Enforced by:** review:Does the change document observed friction and review the boundary?
- **Gate:** G0

## CLI client boundary

### ARC-043 — relay-cli dependency boundary
- **Level:** MUST
- **Rule:** `relay-cli` MUST limit its internal dependencies to `relay-domain`, `relay-protocol`, and `relay-network`; it MUST NOT depend on `relay-server`, `relay-storage`, `relay-sync`, `relay-core`, `relay-bridge`, `axum`, `tower-http`, `sqlx`, `redis`, `rusqlite`, `reqwest`, `tokio-tungstenite`, or `flutter_rust_bridge`.
- **Why:** Ensures the terminal client exercises the shared domain, protocol, and `relay-network` transport boundary without duplicating transport code or pulling server or storage dependencies.
- **Source:** ADR-025
- **Enforced by:** ci:check_architecture.py
- **Gate:** G2

## New decisions introduced by this file

- ARC-002: Domain remains platform-neutral.
- ARC-003: Keeps dependencies within the settled crate boundary.
- ARC-004: Keeps dependencies within the settled crate boundary.
- ARC-005: Keeps dependencies within the settled crate boundary.
- ARC-006: Keeps dependencies within the settled crate boundary.
- ARC-007: Keeps dependencies within the settled crate boundary.
- ARC-008: Keeps dependencies within the settled crate boundary.
- ARC-009: Keeps dependencies within the settled crate boundary.
- ARC-010: Keeps dependencies within the settled crate boundary.
- ARC-011: Keeps dependencies within the settled crate boundary.
- ARC-013: Keeps server technology at its boundary.
- ARC-014: Keeps client technology in its owning adapter.
- ARC-015: Tests cannot disguise an internal cycle.
- ARC-016: Avoids unnecessary crates and records architectural changes.
- ARC-019: Makes module responsibilities visible.
- ARC-020: Prevents coupling to module internals.
- ARC-021: Keeps transport and adapters outside module use cases.
- ARC-022: Gives every table a single owner.
- ARC-023: Limits the cross-module exception.
- ARC-024: Preserves ownership and the atomic send transaction.
- ARC-025: Keeps wiring explicit and testable.
- ARC-028: Keeps the state machine deterministic and adapters replaceable.
- ARC-029: Avoids duplicated authoritative UI state across the bridge.
- ARC-031: Keeps shared behavior in the Rust engine.
- ARC-032: Keeps UI, bridge and platform responsibilities distinct.
- ARC-036: Allows recovery when ephemeral Redis state is unavailable.
- ARC-039: Reduces accidental coupling.
- ARC-040: Makes boundaries discoverable.
- ARC-041: Makes types and files easier to locate.
