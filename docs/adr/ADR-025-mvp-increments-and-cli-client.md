# ADR-025: Incremental MVP Delivery, CLI Client, and Client HTTP Ownership

- **Status:** Accepted (by the project owner, 2026-12-08)
- **Date:** 2026-12-08
- **Deciders:** project owner

## Context

Gate `G0` has passed (`docs/gates/G0.md`), `ADR-023` (email-verified registration) and `ADR-024` (backend auth and data stack) are `Accepted`, and `server/relay-server` identity/authentication implementation is underway on `dev/g2`. Under the original sequential gate roadmap (`docs/governance/12_release_gates.md`, `docs/plans/ai-accelerated-roadmap.md`), end-to-end user-visible messaging is not exercisable until `G6` (Flutter mobile MVP), after `G1` spikes, `G2` backend auth/WS, `G3` reliability core, `G4` hardening, and `G5` shared client engine.

To let the project owner run and validate real functionality one working slice at a time—starting with accounts and 1:1 persistent terminal chat on a local Mac over Wi-Fi/LAN with Mailpit—the MVP delivery sequence is restructured into five increments (`docs/plans/mvp-increments.md`). Exercising the real client transport boundary from Increment 1 requires a lightweight terminal client (`apps/cli`, `relay-cli`) backed by `relay-network`, rather than throwaway shell scripts or duplicating HTTP/WebSocket code in the binary.

Because `DEC-005` requires an `Accepted` ADR before scaffolding a new application under `apps/` or crate under `crates/`, `DEC-009` requires an `Accepted` ADR before changing `MUST`/`MUST NOT` governance boundaries (`ARC-013`, `ARC-017`, `CE-002`), and `DEC-004` forbids building code or dependencies on a `Proposed` ADR, this ADR records the proposed architectural commitments for owner approval before `apps/cli` and `relay-network` are added.

## Decision

Adopt the following incremental MVP delivery plan, terminal client boundary, and client network ownership model (binding once `Accepted` by the project owner):

1. **Incremental MVP delivery without changing gate criteria:**
   - Deliver the MVP in five owner-verified increments defined in `docs/plans/mvp-increments.md`, advancing to each increment only after the owner exercises the previous one:
     - **Increment 1 — Talk from the terminal** (local Mac server, Wi-Fi/LAN, Mailpit): **1a Accounts** (register, verify email, login/refresh/logout, password reset, devices list/revoke, handle lookup) and **1b Chat** (1:1 conversations, stored messages with history and live delivery over `/v1/ws` pulling forward the `G3` durable send path per `docs/design/g3-send-path.md`, superseding the `G2`-only non-durable relay note).
     - **Increment 2 — Flutter app (Android + iOS):** mobile UI backed by `relay-core`, `relay-storage` (SQLCipher), `relay-sync`, `relay-network`, and `relay-bridge`.
     - **Increment 3 — Multi-device polish:** multi-device history sync, device-management UI, live `4002` revocation UX, and account-deletion tombstone handling (`ADR-022`).
     - **Increment 4 — Read receipts:** explicit delivered/read cursors (`ADR-016`, `receipts` module, `ARC-023`).
     - **Increment 5 — Push notifications:** content-free APNs and FCM background wake-ups (`ADR-011`, `SEC-029`).
   - Reordering execution into increments **MUST NOT** weaken, waive, or remove any `G0`–`G8` gate criterion (`REL-001`–`REL-048`, `REL-005`, `DEC-032`). All `G1`–`G8` evidence requirements remain mandatory at their respective gates before tester (`G7`) or public (`G8`) release.

2. **Rust terminal client at `apps/cli` (`relay-cli`) exercising shared client crates:**
   - Add a binary workspace member `relay-cli` at `apps/cli/` (`DEC-005`, `ARC-016`).
   - `relay-cli` **MUST** depend internally only on `relay-domain`, `relay-protocol`, and `relay-network` so it exercises the same domain, protocol, and transport path that `relay-core` and the mobile app will use.
   - `relay-cli` **MUST NOT** depend on `relay-server`, `relay-storage`, `relay-sync`, `relay-core`, `relay-bridge`, `axum`, `sqlx`, `redis`, `rusqlite`, `flutter_rust_bridge`, `reqwest`, or `tokio-tungstenite`.
   - Create `crates/relay-network` now (`ARC-016`): its first consumer is `relay-cli` (Increment 1), and its second consumer is `relay-core` (Increment 2).

3. **`relay-network` owns both client HTTP and WebSocket transport:**
   - `relay-network` owns client HTTP requests (registration, email verification, login, refresh, logout, password reset, device list/revocation, user lookup, and later REST history/snapshot calls) via **`reqwest`** configured with `default-features = false` and `rustls` TLS (plus JSON body support; never OpenSSL, preserving the `deny.toml` TLS ban and `SEC-023`/`CE-048`).
   - `relay-network` continues to be the exclusive client owner of **`tokio-tungstenite`** (`ARC-014`, `CE-002`) for WebSocket connections (`/v1/ws`), `Authorization: Bearer` upgrade headers (`CE-040`, `SEC-008`, `SEC-009`), in-band `auth.refresh` (`CE-041`), close-code handling (`CE-043`), heartbeat (`CE-045`), and reconnect backoff (`CE-044`).
   - Internal dependencies of `relay-network` remain restricted to `relay-domain`, `relay-protocol` (and `relay-observability` once created per `ARC-018`). `relay-network` retains `#![forbid(unsafe_code)]`, `thiserror` error types, and no `unwrap`/`expect`/`panic` outside tests (`CE-003`).

4. **Dev-only CLI session persistence (`0600` file under user config dir):**
   - Because `relay-cli` is a local developer terminal client without mobile Keychain/Keystore (`SEC-027`) or client SQLCipher (`SEC-026`), `relay-cli` stores its local development session state (server URL, user/device/session identifiers, and current dev session tokens needed across CLI invocations) in a local file under the user's configuration directory (e.g., `$XDG_CONFIG_HOME/relay/` or platform user config directory) created with **`0600`** permissions (`rw-------`, parent directory `0700`).
   - This `0600` file storage is **strictly dev-only for `relay-cli`** and **MUST NEVER** be used for production credentials or mobile client secrets. Mobile clients remain strictly bound by `SEC-026` (SQLCipher key in Keychain/Keystore), `SEC-027` (refresh tokens in Keychain/Keystore), `SEC-028` / `CE-042` (access tokens in `relay-core` memory only), and `SEC-032` (no secrets in VCS or binaries). CLI logs and diagnostics remain bound by `SEC-001`.

5. **Zero-dependency argument parsing (`std::env::args`):**
   - `relay-cli` parses subcommands and flags using `std::env::args` without adding `clap` or another third-party CLI parser unless the project owner explicitly approves adding it later (`SEC-041`, `SEC-043`).

### Rule and configuration impacts (to apply once `Accepted`)

Accepting this ADR authorizes the following coordinated updates (`DEC-009`, `DEC-013`):

- **`deny.toml` (and `docs/governance/enforcement/deny.toml`):** Update the `reqwest` exclusive-owner ban from `wrappers = ["relay-server"]` to `wrappers = ["relay-server", "relay-network"]`.
- **`docs/governance/02_architecture.md`:**
  - Add `relay-cli` to the Crate dependency matrix with allowed internal dependencies `relay-domain, relay-protocol, relay-network` and forbidden crates `relay-server, relay-storage, relay-sync, relay-core, relay-bridge, axum, tower-http, sqlx, redis, rusqlite, reqwest, tokio-tungstenite, flutter_rust_bridge`, backed by a new `ARC` rule.
  - Update `ARC-013` (and `ARC-014` as needed) so `reqwest` production usage is shared exclusively between `relay-server` (server outbound HTTP) and `relay-network` (client HTTP with `rustls`, no default features), rather than `relay-server` alone.
  - Update `ARC-017` creation order to note that `relay-network` and `apps/cli` are created alongside Increment 1 prior to `relay-bridge`, `relay-core`, `relay-storage`, and `relay-sync`.
- **`docs/governance/06_client_engine.md` (`CE-002`):** Permit `reqwest` (`default-features = false`, `rustls`) exclusively in `relay-network` among client crates, while keeping `reqwest` forbidden in all other client crates and `relay-cli`.
- **`docs/governance/enforcement/scripts/check_architecture.py` (and its self-tests):** Add `'relay-cli': {'relay-domain', 'relay-protocol', 'relay-network'}` to `ALLOWED`, update `OWNERS` so `reqwest` is permitted only for `{'relay-server', 'relay-network'}`, and keep `tokio-tungstenite` exclusive to `relay-network`.

## Consequences

*(Maps from `doc 02 §4` Trade-offs.)*

- **Positive:** Gives the project owner an interactive, durable 1:1 terminal chat client early (Increment 1) instead of waiting for `G6` mobile UI; validates real HTTP auth, WebSocket upgrades, and durable `g3-send-path.md` messaging end to end against `relay-server`; prevents `relay-cli` from becoming throwaway code by routing all network logic through `relay-network`, `relay-protocol`, and `relay-domain`; keeps `reqwest` and `tokio-tungstenite` out of `relay-cli` and `relay-core`; avoids extra `clap` supply-chain surface (`SEC-041`, `SEC-043`).
- **Negative:** Pulls forward `relay-network` creation ahead of `relay-core` and `G1` spikes (`ARC-017`), requiring a governed `ARC-013`/`CE-002`/`deny.toml`/`check_architecture.py` update for `reqwest` dual ownership (`relay-server` and `relay-network`); pulls `G3` durable send-path implementation forward into Increment 1b before `G4` rate limits; `0600` local session storage is an accepted dev-only convenience that cannot carry over to production mobile builds (`SEC-026`–`SEC-028`); manual `std::env::args` parsing increases boilerplate slightly as CLI commands expand.

## Alternatives considered

- **Wait until `G6` Flutter MVP before interactive owner testing (keep strict gate order):** Preserves `ARC-017` creation order untouched, but leaves the backend unexercised by a real Rust client for weeks and delays owner feedback on account and chat flows until mobile UI, spikes, and SQLCipher are all complete.
- **Test with `curl` / `websocat` shell scripts instead of `apps/cli` and `relay-network`:** Avoids adding a workspace crate and touching `ARC-013`/`deny.toml`, but builds no reusable client transport crate, duplicates protocol framing in shell scripts, and leaves `relay-network` unverified until `G5`.
- **Let `relay-cli` depend on `reqwest` directly or use a separate HTTP crate (e.g., raw `hyper` / `ureq`):** Either leaks HTTP transport details into the binary crate (violating the adapter boundary when `relay-core` later needs auth/REST HTTP) or adds an unvetted second HTTP stack alongside `reqwest` (`prj-docs/03_technology_stack.md` §2).
- **Use an OS keyring crate or `clap` in `relay-cli`:** Adding keyring/CLI crates expands `Cargo.lock` and `deny.toml` license/advisory review (`SEC-041`, `SEC-043`) for a dev-only terminal harness; `0600` file storage and `std::env::args` keep dependencies zero-overhead and can be revisited only if the owner explicitly opts in.

## Revisit when

- The project owner evaluates `relay-cli` ergonomics and decides whether to add `clap` for richer subcommand help/completion,
- Increment 2 (`relay-core` + `apps/mobile`) integrates `relay-network` alongside `relay-storage` and `relay-sync`, to confirm `relay-network` HTTP/WS interfaces serve both `relay-cli` and `relay-core` cleanly without boundary friction (`ARC-042`), or
- Post-`G7` desktop evaluation (`apps/desktop`, `DEC-026`, `DEC-028`) or production CLI tooling is proposed, which would require replacing `0600` file token storage with OS secure storage (`SEC-026`–`SEC-028`).

## Related rules

- `docs/governance/01_decision_governance.md` (`DEC-001`, `DEC-003`, `DEC-004`, `DEC-005`, `DEC-009`, `DEC-010`, `DEC-011`, `DEC-013`, `DEC-032`)
- `docs/governance/02_architecture.md` (`ARC-007`, `ARC-008`, `ARC-012`, `ARC-013`, `ARC-014`, `ARC-016`, `ARC-017`, `ARC-042`)
- `docs/governance/06_client_engine.md` (`CE-001`, `CE-002`, `CE-003`, `CE-040`, `CE-041`, `CE-042`, `CE-043`, `CE-044`, `CE-045`, `CE-048`)
- `docs/governance/09_security_privacy.md` (`SEC-001`, `SEC-008`, `SEC-009`, `SEC-023`, `SEC-026`, `SEC-027`, `SEC-028`, `SEC-032`, `SEC-041`, `SEC-043`)
- `docs/governance/12_release_gates.md` (`REL-001`–`REL-048`, `REL-005`)
