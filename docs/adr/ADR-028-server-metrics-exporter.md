# ADR-028: Server Metrics Exporter and Exposition Design

- **Status:** Accepted
- **Date:** 2026-12-09
- **Deciders:** project owner, 2026-12-22 (owner rule: accept when Claude, codex and codex2 agree; they agreed after a recorded multi-round review)

## Context

`prj-docs/03_technology_stack.md` §1 (line 32) and §9 (lines 413–430) specify **`tracing + Prometheus + Grafana`** for observability and require server metrics covering WebSocket connections, connection memory, CPU, message accept and fan-out latency, database query latency and pool saturation, outbox lag/attempts/dead-letter counts, Redis latency, queue depth and slow consumers, reconnect rate, sync catch-up duration, rate-limit rejections, and auth failures (`OPS-001`–`OPS-006`, `OPS-010`–`OPS-012`, `OPS-016`–`OPS-017`, `OPS-032`, `BE-020`, `BE-049`). `prj-docs/04_repository_structure.md` §3 (line 206) assigns `/metrics` exposition to `relay-server` (`server/relay-server/src/observability/` at line 110).

However, neither `prj-docs/` nor any `Accepted` ADR selects the Rust metrics crate, `/metrics` listener isolation model, or metric naming/label contract. Because `DEC-001` and `DEC-004` prohibit adding dependencies or building on undecided stack choices, the transactional outbox publisher shipped with an `OutboxMetrics` port and an in-memory `AtomicOutboxMetrics` adapter (`server/relay-server/src/infrastructure/outbox/publisher.rs:24-70`) while deferring Prometheus wiring to a follow-up task once an ADR is accepted.

This decision is constrained by:
- **Redaction and cardinality (`SEC-001`):** Metrics and labels MUST NOT contain message bodies, auth/push tokens, cryptographic keys, or high-cardinality user/device/conversation identifiers (`user_id`, `device_id`, `session_id`, `conversation_id`, `handle`, `email`, IPs).
- **Crate and composition boundaries (`ARC-011`, `ARC-013`, `ARC-018`, `ARC-025`):** `crates/relay-observability` MUST NOT be created until client and server share helpers (`ARC-018`), so server metrics crates stay confined to `server/relay-server/`. `src/bootstrap.rs` is the sole composition root; global singletons are prohibited except a metrics registry (`ARC-025`).
- **Async runtime & lifecycle (`BE-030`, `BE-031`, `BE-045`):** Hot-path metric recording MUST NOT perform blocking I/O or panic; synchronous lock sections must remain short; any background HTTP listener task MUST participate in `CancellationToken` shutdown and `JoinSet` tracking.
- **Configuration & exposure (`BE-047`, `OPS-017`, `OPS-024`):** `/metrics` MUST be scrapeable by Prometheus without exposing operational telemetry on the public client API surface; listener configuration MUST come from validated environment variables.
- **Supply chain & MSRV (`WF-017`, `WF-018`, `WF-020`, `SEC-041`, `deny.toml`):** Selected crates MUST use licenses allowed in `deny.toml`, be actively maintained, introduce zero unaddressed RustSec advisories, compile cleanly under workspace `rust-version = "1.100"` (`edition = "2024"`), and avoid unnecessary transitive bloat.

## Decision

Adopt **`prometheus-client` (`0.26.0`)** as Relay's server metrics library and Prometheus/OpenMetrics exporter, confined to `server/relay-server/`, with an explicit `Registry` wired in `bootstrap.rs` and a dedicated internal `/metrics` listener:

### 1. Crate choice and dependency boundary

- Declare `prometheus-client = "0.26.0"` in root `[workspace.dependencies]` (`WF-017`) using its default feature set (do **not** enable `protobuf` / `openmetrics_protobuf` / `prometheus_protobuf`, avoiding `prost` codegen/runtime dependencies).
- Reference `prometheus-client.workspace = true` exclusively in `server/relay-server/Cargo.toml` (`ARC-011`, `ARC-013`), and add an exclusive-owner rule to `deny.toml` (`wrappers = ["relay-server"]`).
- Keep `crates/relay-observability/` uncreated (`ARC-018`); place server instrumentation types under `server/relay-server/src/observability/` (`prj-docs/04_repository_structure.md` §1 line 110).

### 2. Registry ownership and `OutboxMetrics` port implementation

- **Explicit `Registry` (`ARC-025`, `ARC-012`):** `server/relay-server/src/observability/` defines a `ServerMetrics` struct owning a `prometheus_client::registry::Registry` and pre-registered typed metric handles (`Counter`, `Gauge`, `Histogram`, and `Family<Labels, Metric>`). `bootstrap.rs` constructs one `Arc<ServerMetrics>` at startup and injects it into adapters, handlers, and background workers—avoiding process-global mutable state so parallel unit/integration tests remain completely isolated.
- **Implementing `OutboxMetrics` (`server/relay-server/src/infrastructure/outbox/publisher.rs:24-30`):** Implement `PrometheusOutboxMetrics` (wrapping handles from `ServerMetrics`) for `OutboxMetrics`:
  - `published(n)` increments `relay_outbox_attempts_total{outcome="published"}` by `n` (via `prometheus-client` `Counter` named `relay_outbox_attempts`, which emits `_total` in text exposition).
  - `failed(n)` increments `relay_outbox_attempts_total{outcome="failed"}` by `n`.
  - `dead_lettered(n)` increments `relay_outbox_dead_letter_total` by `n` (and `OutboxPublisher` continues emitting `tracing::warn!` for immediate alerting visibility under `BE-020`).
  - `lag(duration)` stores `duration.as_secs_f64()` in `relay_outbox_lag_seconds` (`Gauge<f64, AtomicU64>`).
  - `purged(n)` increments `relay_outbox_purged_total` by `n` (and retention job errors increment `relay_retention_runs_total{job="outbox_cleanup",outcome="error"}` per `BE-049` / `OPS-032`).
- Keep `AtomicOutboxMetrics` in `publisher.rs` for dependency-free outbox unit tests; `bootstrap::run()` wires `PrometheusOutboxMetrics`.

### 3. `/metrics` exposition and network isolation (`OPS-017`)

- **Separate internal listener, never on the public router:** Add optional `RELAY_METRICS_ADDR: Option<SocketAddr>` to server configuration (`Config::from_env` / `MetricsConfig`, validated at startup per `BE-047`, `OPS-024`).
- **Do NOT mount `/metrics` on `RELAY_BIND_ADDR` (`transport/http/mod.rs`):** Mounting `/metrics` on the public client API router would expose connection counts, auth-failure counters, rate-limit activity, and pool saturation to internet clients or require mixing Prometheus scrape credentials with user PASETO bearer auth. Instead:
  - When `RELAY_METRICS_ADDR` is configured (e.g., `127.0.0.1:9090` or a private cluster/pod interface in deployment manifests, `OPS-025`), `bootstrap.rs` binds a dedicated `tokio::net::TcpListener` and serves an internal Axum `Router` exposing `GET /metrics` only. The internal listener serves `GET /metrics` with `200 OK`, using `prometheus_client::encoding::text::encode(&mut body, &registry)` and `Content-Type: application/openmetrics-text; version=1.0.0; charset=utf-8`, or, when requested by the `Accept` header, `prometheus_client::encoding::prometheus_text::encode(&mut body, &registry)` and `Content-Type: text/plain; version=0.0.4; charset=utf-8`.
  - The metrics server task shares the server's `CancellationToken` (`axum::serve(...).with_graceful_shutdown(...)`) and is joined during shutdown (`BE-031`, `BE-034`).
  - Network policy / container port mapping restricts `RELAY_METRICS_ADDR` to loopback or the internal monitoring network. When `RELAY_METRICS_ADDR` is unset (e.g., local CLI smoke tests without Prometheus), metrics continue recording in-process with no extra port bound. Unset is permitted only for local development and tests; every deployment configuration MUST set `RELAY_METRICS_ADDR` (`OPS-017`).

### 4. Cardinality and `SEC-001` label hygiene

- Every labelled metric MUST use a `Family<L, M>` whose label key `L` is a Rust struct deriving `EncodeLabelSet` (`#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq, EncodeLabelSet)]`) with fields constrained to closed `EncodeLabelValue` enums or fixed `&'static str` route templates.
- Label structs MUST NOT contain `user_id`, `device_id`, `session_id`, `conversation_id`, `message_id`, `request_id`, `handle`, `email`, client IP, error text, tokens, or message content (`SEC-001`).
- HTTP route labels MUST use `MatchedPath` template strings (`"/v1/auth/login"`, `"/v1/ws"`), collapsing unmatched paths to `"unmatched"` (consistent with `trace_route` in `server/relay-server/src/transport/http/mod.rs`) so 404 probes cannot create unbounded series.

### 5. Hot-path cost and test strategy

- **Hot-path cost:** Unlabelled integer counter increments and gauge stores use relaxed atomics without heap allocation; floating-point gauge arithmetic may use a compare-exchange loop. The default `Gauge` uses `i64`/`AtomicI64`. Labelled `Family` lookups use a `parking_lot::RwLock` read lock, taking a write lock on a miss, over a map bounded by the permitted label combinations, with zero string allocation when using `Copy` enum label structs. `Histogram` observations take an internal mutex over pre-allocated bucket state; measure recording and scrape contention in the G4 baseline. Scrape encoding happens off request hot paths in the `/metrics` handler without holding locks across `.await`.
- **Test strategy:**
  1. Unit tests verify `PrometheusOutboxMetrics` updates all five `OutboxMetrics` signals and encodes valid Prometheus/OpenMetrics text without panics (`BE-045`).
  2. Router/HTTP tests verify `GET /metrics` on the public `http::router` returns `404` while `GET /metrics` on the internal metrics router returns `200` with expected metric names, `HELP`/`TYPE` lines, and content type.
  3. Hygiene tests populate sample metrics and assert no UUIDs, emails, handles, or token strings appear anywhere in encoded `/metrics` output (`SEC-001`).
  4. Parallel `#[tokio::test]` execution remains safe because each test constructs its own `ServerMetrics` / `Registry` instance with zero global-state contention.

### 6. `WF-018` Dependency Vetting (`prometheus-client` `0.26.0`)

| Criterion | Assessment |
|---|---|
| **Concrete feature need (`WF-018`)** | Implements `OPS-001`–`OPS-006`, `OPS-010`–`OPS-012`, `OPS-016`–`OPS-017`, `OPS-032`, `BE-020`, `BE-049` via Prometheus/OpenMetrics `/metrics` exposition (`prj-docs/03` §9). |
| **License (`deny.toml`)** | `Apache-2.0 OR MIT` — both allowed in `deny.toml` (`[licenses] allow`). Transitive default dependencies (`dtoa`, `itoa`, `parking_lot`, `prometheus-client-derive-encode`) are `MIT` / `Apache-2.0`. |
| **Maintenance** | Official Prometheus Rust client under `prometheus/client_rust` (`crates.io` `0.26.0`), actively maintained. |
| **Known advisories & `cargo deny`** | Zero RustSec advisories on `prometheus-client`; pulls no `unmaintained` crates (`instant` is wasm32-only in `parking_lot_core`, absent from server targets; no `fxhash`, `atty`, or `lazy_static`). Reuses `parking_lot` (`0.12.5`), `itoa` (`1.0.19`), `proc-macro2`, `quote`, and `syn` already in `Cargo.lock`; avoids duplicate `base64` major versions. |
| **Platform support & size** | Pure Rust (`edition = "2021"`, compiles on workspace Rust `1.100`); server-only in `relay-server` (zero Android/iOS cross-compile or mobile binary size impact). Only 4 direct deps (`dtoa`, `itoa`, `parking_lot`, `prometheus-client-derive-encode`) without `prost`/`hyper`/`reqwest`. |

### 7. Metric catalog v1 (`prj-docs/03` §9 & governance rules)

*(Note: `prometheus-client` `Counter` registrations automatically emit the `_total` suffix in text exposition; the Prometheus Metric Name column lists the exported series name. This catalog is the v1 naming contract: new metrics or label values that follow §4 may be added without a superseding ADR; renaming or relabelling a listed metric requires one.)*

| `prj-docs/03` §9 / Rule | Exported Prometheus Metric Name | Type | Bounded Labels (`SEC-001`) | Owning Module / Adapter | Status |
|---|---|---|---|---|---|
| Outbox lag (`OPS-004`, `OPS-010`, `BE-020`) | `relay_outbox_lag_seconds` | `gauge` | none | `infrastructure/outbox` (`OutboxMetrics::lag`) | **Exists** (`AtomicOutboxMetrics`; needs `PrometheusOutboxMetrics`) |
| Outbox attempts (`OPS-004`, `BE-020`) | `relay_outbox_attempts_total` | `counter` | `outcome` (`published` \| `failed`) | `infrastructure/outbox` (`OutboxMetrics::{published, failed}`) | **Exists** (tracked separately as `published`+`failed` in `AtomicOutboxMetrics`) |
| Outbox dead-letter count (`OPS-004`, `OPS-010`, `BE-020`) | `relay_outbox_dead_letter_total` | `counter` | none | `infrastructure/outbox` (`OutboxMetrics::dead_lettered`) | **Exists** (`AtomicOutboxMetrics`; needs `PrometheusOutboxMetrics`) |
| Outbox retention purged (`OPS-032`, `BE-049`) | `relay_outbox_purged_total` | `counter` | none | `infrastructure/outbox` (`OutboxMetrics::purged`) | **Exists** (`AtomicOutboxMetrics`; needs `PrometheusOutboxMetrics`) |
| Active WebSocket connections (`OPS-001`) | `relay_ws_connections_active` | `gauge` | none | `transport/ws` (`ConnectionRegistry`) | **Later** (wire on `register`/`unregister`) |
| Memory per connection (`OPS-001`) | `relay_process_resident_memory_bytes` + `relay_ws_connection_memory_bytes_estimate` | `gauge` | none | `observability/` + `transport/ws` | **Later** (G4 profiling/capacity) |
| CPU (`OPS-001`) | `relay_process_cpu_seconds_total` | `counter` | none | `observability/` (Linux `/proc/self/stat` or container cgroup scrape) | **Later** (G4 capacity baseline) |
| Message accept latency p50/p95/p99 (`OPS-002`, `OPS-012`) | `relay_message_accept_duration_seconds` | `histogram` | `outcome` (`accepted` \| `duplicate` \| `conflict` \| `error`) | `modules/messaging` / `transport/ws` | **Later** (G3/G4) |
| Fan-out latency (`OPS-002`) | `relay_message_fanout_duration_seconds` | `histogram` | none | `transport/ws` / `infrastructure/outbox` | **Later** (G3/G4) |
| DB query latency (`OPS-003`) | `relay_db_query_duration_seconds` | `histogram` | `operation` (fixed static op name), `outcome` (`ok` \| `err`) | `infrastructure/postgres` | **Later** (G4) |
| DB pool saturation (`OPS-003`, `OPS-011`) | `relay_db_pool_connections` | `gauge` | `state` (`active` \| `idle` \| `max`) | `infrastructure/postgres` | **Later** (G4) |
| Redis latency (`OPS-005`) | `relay_redis_command_duration_seconds` | `histogram` | `command` (fixed op), `outcome` (`ok` \| `err`) | `infrastructure/redis` | **Later** (G4 multi-instance) |
| Redis degraded status (`OPS-016`, `ARC-036`) | `relay_redis_degraded` | `gauge` | none (`0` healthy, `1` degraded) | `infrastructure/redis` (never part of `/readyz`, `OPS-016`) | **Later** (when Redis adapter lands) |
| Queue depth (`OPS-005`) | `relay_ws_outbound_queue_depth` | `histogram` | none | `transport/ws` (`ConnectionHandle`) | **Later** (G4) |
| Slow-consumer count (`OPS-005`, `BE-033`) | `relay_ws_slow_consumer_disconnects_total` | `counter` | none | `transport/ws` (close `4008`) | **Later** (G3/G4) |
| Reconnect rate (`OPS-006`, `OPS-012`) | `relay_ws_connections_total` | `counter` | `kind` (`initial` \| `reconnect`) or total connects rate | `transport/ws` (`sync.hello` / upgrade) | **Later** (G4) |
| Sync catch-up duration (`OPS-006`) | `relay_sync_catchup_duration_seconds` | `histogram` | `outcome` (`caught_up` \| `reset_required` \| `error`) | `modules/sync` / `transport/ws` | **Later** (G3/G4) |
| Rate-limit rejections (`OPS-006`, `SEC-018`–`022`) | `relay_rate_limit_rejections_total` | `counter` | `scope` (`login` \| `register` \| `send` \| `ws_connect` \| `ws_frame`) | `transport/http` + `transport/ws` | **Later** (G4) |
| Auth failures (`OPS-006`) | `relay_auth_failures_total` | `counter` | `surface` (`http_login` \| `http_refresh` \| `http_bearer` \| `ws_upgrade` \| `ws_refresh`), `reason` (fixed code) | `modules/auth` + `transport/http` + `transport/ws` | **Later** (G2/G4) |
| Retention job progress & failures (`OPS-032`, `BE-049`) | `relay_retention_runs_total`, `relay_retention_deleted_rows_total` | `counter` | `job` (`outbox_cleanup` \| `event_prune` \| `session_cleanup`), `outcome` (`ok` \| `error`) | `modules/retention` + `infrastructure/outbox` | **Later** (G7; outbox purge counter exists) |
| Mobile startup / battery / memory (`OPS-007`) | n/a (client telemetry) | n/a | n/a | `apps/mobile/` / `crates/relay-core` | **Client-side** (out of scope of server `/metrics` exporter) |

## Consequences

- **Positive:** Minimal dependency delta (reuses `parking_lot`, `itoa`, and proc-macro crates already in `Cargo.lock`); official Prometheus/OpenMetrics semantics; zero global mutable singleton so tests run cleanly in parallel; compile-time typed `EncodeLabelSet` structs enforce `SEC-001` and bound cardinality; relaxed atomic integer counter increments and gauge stores on hot paths; dedicated `RELAY_METRICS_ADDR` listener keeps `/metrics` off the public internet router without adding auth complexity to Prometheus scrapes.
- **Negative:** No process-global `metrics::counter!` macro convenience—services and adapters receive `Arc<ServerMetrics>` or port adapters (`OutboxMetrics`) explicitly via `bootstrap.rs` (consistent with Relay's hexagonal architecture); `prometheus-client` does not bundle a Linux `/proc` process collector (CPU and RSS gauges require either a small Linux `/proc/self/stat` reader or container/node_exporter metrics at G4); deployments must expose or scrape the second internal port (`RELAY_METRICS_ADDR`) inside the monitoring network.

## Alternatives considered

| Option | Versions & License | Maintenance & MSRV | Transitive Deps Added | `OutboxMetrics` & Registry Model | `/metrics` Exposure & Cardinality | Hot Path & Testing | Decision |
|---|---|---|---|---|---|---|---|
| **(a) `metrics` + `metrics-exporter-prometheus`** | `metrics` `0.24.6` (`MIT`), `metrics-exporter-prometheus` `0.19.0` (`MIT AND Apache-2.0`) | Active (`metrics-rs` org); MSRV `1.71.1` / `1.85.0` | `metrics-util`, `quanta`, `evmap`, `indexmap`, `ipnet`, `base64 ^0.22` (duplicate alongside workspace `0.23.1`), `thiserror`; default features also pull `hyper`, `hyper-util`, `http-body-util`, `hyper-rustls` | Implement `OutboxMetrics` using `metrics::counter!` / `gauge!` macros backed by a global recorder installed once in `bootstrap.rs` | `PrometheusHandle::render()` inside an internal Axum listener (with `default-features = false`), or built-in `hyper` listener via `http-listener`; string key-value labels allow accidental high-cardinality labels unless wrapped | Fast after handle caching, but ad-hoc macro calls hash key+labels (`rapidhash`); parallel tests collide on global recorder unless using `with_local_recorder` | **Not chosen:** Duplicate `base64` (`0.22` vs `0.23.1`), heavier deps (`quanta`, `evmap`), global-recorder test friction, and untyped string labels |
| **(b) `prometheus` (`tikv/rust-prometheus`)** | `prometheus` `0.14.0` (`Apache-2.0`) | Community/TiKV maintained; MSRV `1.81.0` (`1.82` in docs) | `default = ["protobuf"]` pulls `protobuf ^3.7.2`, `thiserror ^2.0`, `parking_lot ^0.12`, `cfg-if`, `fnv`, `lazy_static ^1.4`, `memchr`; optional `procfs` / `reqwest ^0.12` (older than workspace `0.13.5`) | Implement `OutboxMetrics` wrapping `IntCounter` / `Gauge` registered on an explicit `prometheus::Registry` | Internal Axum `GET /metrics` calling `TextEncoder::encode`; classic Prometheus text only (no OpenMetrics); string slice labels (`&[&str]`) require manual slice-length/cardinality discipline | Atomic counters; `Histogram` uses `parking_lot::RwLock`/atomics; parallel tests ok with explicit `Registry` | **Not chosen:** Pulls `protobuf ^3.7.2` + `lazy_static` by default, `reqwest ^0.12` if push enabled, lacks OpenMetrics, and is less idiomatic than official `prometheus-client` |
| **(c) `prometheus-client` (`prometheus/client_rust`)** | `prometheus-client` `0.26.0` (`Apache-2.0 OR MIT`) | Official Prometheus org; `edition = "2021"` | `dtoa ^1.0`, `itoa ^1.0` (already in `Cargo.lock`), `parking_lot ^0.12` (already in `Cargo.lock`), `prometheus-client-derive-encode ^0.5.1`; optional `prost` unused | Explicit `Registry` in `ServerMetrics` wired via `bootstrap.rs`; `PrometheusOutboxMetrics` implements `OutboxMetrics` | Internal Axum `GET /metrics` on `RELAY_METRICS_ADDR` encoding OpenMetrics / Prometheus text; compile-time `EncodeLabelSet` structs prevent untyped/PII labels | Relaxed atomics for integer counters and gauge stores, CAS for floating-point gauge arithmetic; `Family` uses an RwLock and `Histogram` a mutex; isolated `Registry` per test | **Recommended:** Cleanest supply-chain footprint, zero `base64`/`protobuf`/`lazy_static` bloat, compile-time `SEC-001` label safety, zero global-state test contention |
| **(d) OpenTelemetry metrics + OTLP (`opentelemetry` / `opentelemetry_sdk` / `opentelemetry-otlp`)** | `0.33.1` (`Apache-2.0`) | Active CNCF; pre-1.0 churn; MSRV `1.75.0` | Heavy graph: `opentelemetry-proto`, `tonic ^0.14.1`, `prost ^0.14`, `reqwest ^0.13.1`, `opentelemetry-http`, `h2` | Implement `OutboxMetrics` on `Meter` instruments pushing via periodic OTLP reader (or bridging via `opentelemetry-prometheus` -> `prometheus`) | OTLP push requires an OpenTelemetry Collector (`DEC-006` infrastructure addition) rather than `OPS-017` `/metrics` pull unless adding extra Prometheus bridge crates | Higher allocation/SDK overhead on periodic collection; complex test harness (`InMemoryMetricExporter`) | **Not chosen:** Pre-1.0 breaking churn, massive dependency tree (`tonic`/`prost`), introduces OTel Collector infrastructure outside `prj-docs/03` §1 (`DEC-006`) |

## Follow-up implementation task outline (after `Accepted`)

No code changes are part of this ADR. Once accepted by the project owner, a follow-up code task implements the decision across:

1. `Cargo.toml` and `Cargo.lock` — add `prometheus-client = "0.26.0"` under `[workspace.dependencies]`.
2. `deny.toml` — add `{ crate = "prometheus-client", wrappers = ["relay-server"], ... }` under `[bans] deny`.
3. `server/relay-server/Cargo.toml` — depend on `prometheus-client.workspace = true`.
4. `server/relay-server/src/lib.rs` and `server/relay-server/src/observability/mod.rs` — add `pub mod observability;` owning `ServerMetrics`, `Registry`, `PrometheusOutboxMetrics` (implementing `OutboxMetrics`), and `GET /metrics` response encoding.
5. `server/relay-server/src/config/mod.rs` — add optional `RELAY_METRICS_ADDR` parsing/validation (`MetricsConfig`) in startup config (`BE-047`, `OPS-024`).
6. `server/relay-server/src/transport/http/metrics.rs` (or `observability/http.rs`) — minimal internal Axum `Router` exposing `GET /metrics` only (kept separate from `transport/http/mod.rs` public `router`).
7. `server/relay-server/src/bootstrap.rs` — initialize `Arc<ServerMetrics>`, pass `PrometheusOutboxMetrics` to `OutboxPublisher`, and spawn the tracked internal `/metrics` listener with `CancellationToken` when `RELAY_METRICS_ADDR` is configured.
8. `server/relay-server/tests/metrics.rs` — integration tests for `OutboxMetrics` exposition, `/metrics` isolation from public `RELAY_BIND_ADDR`, and `SEC-001` label hygiene.
9. `docs/STRUCTURE.md` — add `server/relay-server/src/observability/` entry when the folder is created.
10. `infrastructure/monitoring/prometheus/` and `infrastructure/monitoring/grafana/` (`OPS-009`) — Dead-letter alerting is required by G3 (BE-020); Redis-degraded metric and alert must accompany Redis integration (OPS-016, G2). OPS-010–OPS-012 alerts are required by G4; dashboards by G7.

## Revisit when

- Client and server share non-trivial observability/redaction types (triggering `crates/relay-observability/` creation under `ARC-018`).
- Relay adopts distributed tracing export (OTLP traces) or an external OpenTelemetry Collector (`DEC-006`), prompting re-evaluation of unified OTLP metrics export.
- Gate `G4` load testing (`OPS-001`, `OPS-041`) shows custom process CPU/memory collectors (`procfs`) are needed inside the server binary rather than container/cAdvisor scraping.

## Related rules

- `docs/governance/01_decision_governance.md` (`DEC-001`, `DEC-002`, `DEC-003`, `DEC-004`, `DEC-006`, `DEC-010`, `DEC-011`)
- `docs/governance/02_architecture.md` (`ARC-011`, `ARC-012`, `ARC-013`, `ARC-018`, `ARC-025`)
- `docs/governance/04_backend.md` (`BE-020`, `BE-030`, `BE-031`, `BE-034`, `BE-045`, `BE-047`, `BE-049`)
- `docs/governance/09_security_privacy.md` (`SEC-001`, `SEC-041`, `SEC-042`, `SEC-043`)
- `docs/governance/11_operations.md` (`OPS-001`–`OPS-012`, `OPS-016`, `OPS-017`, `OPS-024`, `OPS-025`, `OPS-032`)
- `docs/governance/13_workflow.md` (`WF-015`, `WF-017`, `WF-018`, `WF-020`, `WF-031`, `WF-033`, `WF-034`)
