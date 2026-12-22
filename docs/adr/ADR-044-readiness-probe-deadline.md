# ADR-044: Whole-probe PostgreSQL readiness deadline

- **Status:** Accepted
- **Date:** 2026-12-22
- **Deciders:** project owner, 2026-12-22 (owner rule: accept when Claude, codex and codex2 agree; they agreed after a recorded multi-round review)

## Context

At `2c116c6`, `server/relay-server/src/transport/http/mod.rs:57` executes SELECT 1 and `:76` awaits the probe without a timeout. `server/relay-server/src/infrastructure/postgres/mod.rs:14` sets a 5-second acquisition timeout, which neither bounds the whole probe nor running query time. Existing `transport/http/mod.rs:163` tests readiness crossing shutdown.

OPS-015 keeps liveness independent of dependencies; OPS-016 makes readiness PostgreSQL-only with Redis degradation handled separately; OPS-018 makes drain mark readiness false first. None selects a probe deadline. [Plan owner decision 8](../plans/next-steps-2026-12-22.md) recommends 2 seconds.

## Decision

Recommend **2 seconds for the complete PostgreSQL probe**, covering pool acquisition and query execution together in one `tokio::time::timeout`. The handler first checks the drain flag; a draining server returns `503` without waiting. Only successful completion before the deadline, followed by a second ready-flag check, returns `200`. Timeout and PostgreSQL error return `503`; preserve sanitized diagnostics, using a fixed timeout category without database URLs or SQL/provider details.

Drop/cancel the probe future on timeout and verify that repeated timed-out probes do not exhaust the pool. This bounds application waiting, not an assertion that PostgreSQL has instantly killed all backend work. Do not change the 5-second general pool acquisition timeout, add Redis to readiness, or change `/healthz`. Redis degradation still needs its own metric and alert when integrated. This ADR does not decide the metrics exporter (ADR-028).

Implementation is confined to the shared readiness helper, its tests and operational endpoint documentation. Use paused time/pending probe tests to show the whole deadline includes acquisition/query waiting; cover prompt success, database error, timeout returning 503, drain before/during probe, repeated cancellation/pool reuse, and dependency-free liveness. Record environment and false failures when assessing the proposed value.

## Consequences

- **Positive:** Prevents an indefinitely pending health request and keeps drain semantics and PostgreSQL-only readiness intact.
- **Negative:** A healthy but overloaded database may miss two seconds and remove capacity. Probe cancellation/pool reuse must be verified; this is not a database statement timeout.

## Alternatives considered

- **1 second:** Faster failure detection, greater false-failure risk on contention.
- **5 seconds:** Matches the existing acquisition timeout but permits slower failure detection; still requires a whole-probe bound.
- **Query-only or pool-only timeout:** Leaves another stage unbounded.
- **No deadline:** Current behavior can hang despite the acquisition setting.

## Revisit when

Measured readiness latency on the Q4 hosting target approaches the deadline, pool cancellation leaks capacity, or orchestration probe intervals/timeouts require a different budget.

## Related rules

- `docs/governance/01_decision_governance.md` (`DEC-001`, `DEC-003`, `DEC-004`, `DEC-010`, `DEC-011`)
- `docs/governance/11_operations.md` (`OPS-014`, `OPS-015`, `OPS-016`, `OPS-018`)
- `docs/governance/09_security_privacy.md` (`SEC-001`)
- `docs/governance/12_release_gates.md` (`REL-025`)
- `docs/governance/13_workflow.md` (`WF-014`, `WF-034`)
