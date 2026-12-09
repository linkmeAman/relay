# Repository structure

Current folders only; planned crates/features are added with their first consumer (ARC-016..ARC-018). Source layout: `prj-docs/04_repository_structure.md:15`, `:166`, `:208`; client boundary: ADR-018, ADR-025. Each task that adds a folder updates this index and its crate/app README.

| Folder | Responsibility |
|---|---|
| `.agents/` | Local agent workflow skills. |
| `.github/` | CI workflows and PR review template. |
| `apps/` | Platform entrypoints and application shells. |
| `apps/cli/` | Increment 1 terminal client using relay-network. |
| `apps/mobile/` | Mobile app track (Increment 2a accounts, Flutter UI + bridge wiring). |
| `apps/mobile/lib/bridge/generated/` | Generated Dart API/codecs, never handwritten. |
| `apps/mobile/lib/services/engine/` | Flutter engine lifecycle, URL switching, and `sessionStream` service. |
| `apps/mobile/lib/services/secure_storage/` | `flutter_secure_storage` persistence for `StoredSession` and `serverUrl`. |
| `crates/` | Reusable Rust client/domain/protocol crates. |
| `crates/relay-domain/` | Shared entities, identifiers, clocks, and domain errors; no I/O. |
| `crates/relay-protocol/` | Shared HTTP/wire DTOs, limits, and serialization. |
| `crates/relay-sync/` | Sans-I/O cursor sync and pending-send machine; snapshot completion contract pending SY1 clarification. |
| `crates/relay-network/` | Shared client HTTP transport and redacted network errors. |
| `crates/relay-core/` | EngineRuntime and account application orchestration. |
| `crates/relay-core/src/account/` | Account use cases, transport port/adapter, and memory session. |
| `crates/relay-core/tests/` | Fake-backed account and runtime regression tests. |
| `crates/relay-core/tests/support/` | AccountApi fake and deterministic credential fixtures. |
| `crates/relay-bridge/` | Only FRB-owning crate; codegen config and thin Flutter facade. |
| `crates/relay-bridge/src/api/` | Handwritten coarse account/lifecycle API and safe DTOs. |
| `server/` | Backend applications. |
| `server/relay-server/` | Axum HTTP/WS server, application modules, and infrastructure adapters. |
| `server/relay-server/src/infrastructure/outbox/` | Transactional notification pointer models, ports, retry policy, and in-process wake bus. |
| `docs/` | Evolving architecture, API, operational, test, and folder-map documentation. |
| `docs/adr/` | Decision records; only owner-accepted ADRs authorize architecture. |
| `docs/design/` | Backend contracts, acceptance matrix, and durable-send design. |
| `docs/dev/` | Local development and increment verification instructions. |
| `docs/gates/` | Recorded governance/release gate evidence. |
| `docs/governance/` | Binding rulebook, waivers, and enforcement assets/scripts. |
| `docs/plans/` | Delivery increments and roadmap. |
| `docs/protocol/` | Versioned protocol specifications and golden fixtures. |
| `docs/security/` | Authentication threat model and security review evidence. |
| `docs/spikes/` | Throwaway spike specifications and recorded results. |
| `infrastructure/` | Local and deployment infrastructure definitions. |
| `infrastructure/docker/` | Local container stack and instructions (Podman runtime). |
| `scripts/` | Development, test, and smoke-test entrypoints. |
| `prj-docs/` | Read-only original project, architecture, stack, and layout specification. |
| `.scratch/` | Ignored lane-local handoff and gate logs; not shipped. |
| `target/` | Ignored Rust build output; not shipped. |
