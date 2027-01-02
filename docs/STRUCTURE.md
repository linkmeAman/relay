# Repository structure

Current folders only; planned crates/features are added with their first consumer (ARC-016..ARC-018). Source layout: `prj-docs/04_repository_structure.md:15`, `:166`, `:208`; client boundary: ADR-018, ADR-025. Each task that adds a folder updates this index and its crate/app README.

| Folder | Responsibility |
|---|---|
| `.github/` | CI workflows, PR review template, composite actions, and helper scripts. |
| `.github/actions/` | Composite Actions shared by workflows. |
| `.github/actions/release-cache/` | Shared cache keys and paths for Android release warm-up and restore jobs. |
| `.github/scripts/` | Helper scripts and their tests for changelog sections, APK signer and release file checks, the update announcement, post-merge verification, and release workflows. |
| `.github/scripts/fixtures/` | Example announcement files for the script tests. |
| `.github/workflows/` | GitHub Actions: governance checks, Rust CI, mobile CI, dependency audit, release, update announcement, and post-merge verification. |
| `.sqlx/` | Committed SQLx offline query metadata for macros without a database. |
| `apps/` | Platform entrypoints and application shells. |
| `apps/cli/` | Increment 1 terminal client using relay-network. |
| `apps/cli/src/` | CLI argument parsing, commands, session file, and live WS client. |
| `apps/cli/tests/` | CLI integration tests against in-process fakes. |
| `apps/cli/tests/support/` | CLI test fakes and fixtures. |
| `apps/mobile/` | Mobile app track (Increment 2a accounts, Flutter UI + bridge wiring). |
| `apps/mobile/android/` | Android platform shell (`dev.relay.app`; cleartext HTTP only in the debug manifest). |
| `apps/mobile/ios/` | iOS platform shell. |
| `apps/mobile/lib/app/` | App composition, engine bridge, lifecycle observer, and the single go_router with session redirect. |
| `apps/mobile/lib/app/router/` | Route names/constants and the session redirect wiring. |
| `apps/mobile/lib/app/screens/` | App-level boot screen shown while the session restores. |
| `apps/mobile/lib/bridge/generated/` | Generated Dart API/codecs, never handwritten. |
| `apps/mobile/lib/core/` | Shared feature-free layers: errors, localization, UI, and validation. |
| `apps/mobile/lib/core/errors/` | Typed failures, bridge error mapper, and user-facing error text. |
| `apps/mobile/lib/core/l10n/` | English ARB template and generated `AppLocalizations`. |
| `apps/mobile/lib/core/ui/` | Shared `Relay*` widgets, Material 3 theme, design tokens, and formatting. |
| `apps/mobile/lib/core/validation/` | Server-matched field validation shared by the auth forms. |
| `apps/mobile/lib/features/auth/` | Server URL, login, registration, email verification, forgot/reset password (`data/`, `application/`, `presentation/`). |
| `apps/mobile/lib/features/chat/` | Chats list, new chat, and conversation timeline on `ChatRepository` (`data/`, `application/`, `presentation/`). |
| `apps/mobile/lib/features/devices/` | Device list and revocation on `DevicesRepository` (`data/`, `application/`, `presentation/`). |
| `apps/mobile/lib/features/profile/` | "You" profile screen on `ProfileRepository` (`data/`, `application/`, `presentation/`). |
| `apps/mobile/lib/features/settings/` | Settings tab: account card, devices and revoke, handle lookup, sign out (`data/`, `application/`, `presentation/`). |
| `apps/mobile/lib/services/engine/` | Flutter engine lifecycle, URL switching, and `sessionStream` service. |
| `apps/mobile/lib/services/mail_app/` | Platform adapter for opening the user's email app from code screens. |
| `apps/mobile/lib/services/updates/` | Android update download adapter and state interface. |
| `apps/mobile/lib/services/secure_storage/` | `flutter_secure_storage` persistence for `StoredSession` and `serverUrl`. |
| `apps/mobile/test/` | Unit, router, secure-storage, and widget tests mirroring `lib/`. |
| `crates/` | Reusable Rust client/domain/protocol crates. |
| `crates/relay-domain/` | Shared entities, identifiers, clocks, and domain errors; no I/O. |
| `crates/relay-protocol/` | Shared HTTP/wire DTOs, limits, and serialization. |
| `crates/relay-storage/` | SQLCipher client store and repository API. |
| `crates/relay-storage/migrations/` | Embedded, forward-only client database migrations. |
| `crates/relay-storage/tests/` | Encrypted storage and repository integration tests. |
| `crates/relay-sync/` | Sans-I/O cursor sync, snapshot reset completion, and pending-send machine. |
| `crates/relay-network/` | Shared client HTTP transport and redacted network errors. |
| `crates/relay-network/src/ws/` | Client WS connect/reconnect and inbound event dispatch. |
| `crates/relay-network/tests/` | Fake-server account, conversation, and WS integration tests. |
| `crates/relay-network/tests/support/` | Test server and fixture helpers for the network crate. |
| `crates/relay-core/` | EngineRuntime and account application orchestration. |
| `crates/relay-core/src/chat/` | Chat use cases, transport port and encrypted store handle. |
| `crates/relay-core/src/account/` | Account use cases, transport port/adapter, and memory session. |
| `crates/relay-core/tests/` | Fake-backed account and runtime regression tests. |
| `crates/relay-core/tests/support/` | AccountApi fake and deterministic credential fixtures. |
| `crates/relay-bridge/` | Only FRB-owning crate; codegen config and thin Flutter facade. |
| `crates/relay-bridge/src/api/` | Handwritten coarse account/lifecycle API and safe DTOs. |
| `server/` | Backend applications. |
| `server/relay-server/` | Axum HTTP/WS server, application modules, and infrastructure adapters. |
| `server/relay-server/migrations/` | SQLx migrations owning the PostgreSQL schema. |
| `server/relay-server/src/config/` | Environment-driven server configuration. |
| `server/relay-server/src/infrastructure/` | Adapters implementing module ports, plus the shared unit of work. |
| `server/relay-server/src/infrastructure/email/` | SMTP `EmailSender` adapter (Mailpit locally). |
| `server/relay-server/src/infrastructure/outbox/` | Transactional notification pointer models, ports, retry policy, and in-process wake bus. |
| `server/relay-server/src/infrastructure/postgres/` | SQLx repositories for users, auth, devices, conversations, and messaging. |
| `server/relay-server/src/modules/` | Module facades, use cases, ports, models, errors, and the shared unit of work. |
| `server/relay-server/src/modules/auth/` | Register, email verification, login, refresh, logout, and password reset. |
| `server/relay-server/src/modules/conversations/` | Direct conversations, membership, and conversation counters. |
| `server/relay-server/src/modules/devices/` | Device registration, listing, and revocation. |
| `server/relay-server/src/modules/messaging/` | Message send, history, and event fan-out. |
| `server/relay-server/src/modules/receipts/` | Delivered/read receipt writers, ports, models, and errors. |
| `server/relay-server/src/modules/sync/` | User-event paging and sync cursors. |
| `server/relay-server/src/modules/users/` | User rows and the handle/email/password value types. |
| `server/relay-server/src/observability/` | Prometheus `ServerMetrics` registry, `OutboxMetrics` adapter, and internal `/metrics` HTTP listener. |
| `server/relay-server/src/transport/` | HTTP and WS entrypoints wiring module facades to Axum. |
| `server/relay-server/src/transport/http/` | Route handlers, Bearer auth extractor, and error mapping. |
| `server/relay-server/src/telemetry/` | Redacting JSON log writer enforcing SEC-001 (no secrets in logs). |
| `server/relay-server/src/transport/ws/` | WS upgrade/auth, connection registry, kicker, and message handler. |
| `server/relay-server/tests/` | PostgreSQL repository, schema, and health integration tests. |
| `docs/` | Evolving architecture, API, operational, test, and folder-map documentation. |
| `docs/adr/` | Decision records; only owner-accepted ADRs authorize architecture. |
| `docs/design/` | Backend contracts, acceptance matrix, and durable-send design. |
| `docs/design/v2/` | Owner-approved v2 UI design specifications. |
| `docs/dev/` | Local development and increment verification instructions. |
| `docs/gates/` | Recorded governance/release gate evidence. |
| `docs/governance/` | Binding rulebook, waivers, and enforcement assets/scripts. |
| `docs/governance/enforcement/` | Checker scripts, lint/deny configs, CI workflow and PR templates. |
| `docs/governance/enforcement/scripts/` | Python governance checkers with their unittest suites. |
| `docs/plans/` | Delivery increments and roadmap. |
| `docs/ideas.md` | Possible future improvements; not decisions. |
| `docs/protocol/` | Versioned protocol specifications and golden fixtures. |
| `docs/protocol/fixtures/` | Golden HTTP and WS protocol fixtures. |
| `docs/qa/` | Manual phone and remote test procedures, device-run records, and traceability. |
| `docs/runbooks/` | Operational procedures for auth cutover, close-code rollout, receipt writers, and Redis outage. |
| `docs/screenshots/` | Gallery of every page of the app, generated from the whole-screen goldens. |
| `docs/security/` | Authentication threat model and security review evidence. |
| `docs/spikes/` | Throwaway spike specifications and recorded results. |
| `docs/spikes/notes/` | Written spike results and owner steps from the bridge, build, and push spikes. |
| `infrastructure/` | Local and deployment infrastructure definitions. |
| `infrastructure/docker/` | Local container stack and instructions (Podman runtime). |
| `infrastructure/monitoring/prometheus/` | Prometheus alerting rules (`OPS-009`, `OPS-010`, `BE-020`). |
| `scripts/` | Development, test, and smoke-test entrypoints. |
| `updates/` | Announcement file for updates in the app, published with GitHub Pages (ADR-074). |
| `prj-docs/` | Read-only original project, architecture, stack, and layout specification. |
| `.scratch/` | Ignored lane-local handoff and gate logs; not shipped. |
| `target/` | Ignored Rust build output; not shipped. |
