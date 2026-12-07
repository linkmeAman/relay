# ADR-018: Rust runtime ownership behind the bridge

- **Status:** Accepted
- **Date:** 2026-12-07
- **Deciders:** project owner (G0 sign-off)

## Context

Runtime and lifecycle mistakes are the most common source of mobile Rust bugs (leaks, deadlocks, work after suspension).

## Decision

Exactly one Tokio runtime per process, owned behind a single `EngineRuntime` handle. The week 3 spike decides whether to use the runtime provided by flutter_rust_bridge or to own one; the choice is recorded here.

**Rules:**
- Mobile runtime uses a small, fixed worker count (start with 2).
- Every spawned task carries a `CancellationToken` and is tracked in a `JoinSet`.
- Engine lifecycle: `start(config)` is idempotent (Flutter hot restart); `pause()` closes the socket and flushes state when the app backgrounds; `resume()` reconnects and syncs; `shutdown()` cancels tasks and awaits them with a timeout.
- No panic may cross the FFI boundary; errors are typed and mapped to bridge-safe values.
- Bridge streams are bounded; slow Dart listeners get coalesced "changed" notifications, not unbounded queues.
- No blocking calls on runtime worker threads.

## Consequences

Not specified in source.

## Alternatives considered

- **Runtime provided by `flutter_rust_bridge` vs. owning one:** The week 3 spike decides whether to use the runtime provided by flutter_rust_bridge or to own one; the choice is recorded here.

## Revisit when

Not specified in source.

## Related rules

- `01_decision_governance.md`
- `03_solid.md`
- `05_protocol.md`
- `06_client_engine.md`
- `07_ui_structure.md`
- `08_ui_design_and_decisions.md`
- `10_testing_quality.md`
- `12_release_gates.md`
