# ADR-068: No Diagnostics from Client Crates until relay-observability Exists

- **Status:** Accepted (by the project owner, 2026-12-26)
- **Date:** 2026-12-26
- **Deciders:** project owner

## Context

Three binding texts can't all be met by a new command in a client crate:

- `WF-015` requires new client engine commands to emit structured `tracing` diagnostics.
- `CE-004` allows client crates to emit diagnostics only through the redaction helpers of `relay-observability`.
- `ARC-018` and ADR-028 forbid creating `relay-observability` before client and server share helpers.

The code of the client crates emits no diagnostics today, so every engine command so far has this gap. (Libraries they use can write their own messages; this record does not change that.) ADR-061 adds commands that handle unsent text, which makes the question due now.

## Decision

**The code of client crates emits no diagnostics until `relay-observability` exists. Until then the duty to emit in `WF-015` does not apply to client crates.**

- "Client crates" means `relay-core`, `relay-storage`, `relay-sync`, `relay-network` and `relay-bridge`.
- `CE-004` and `ARC-018` stay as they are. A client crate does not use `tracing`, `log`, `println!` or a similar output directly.
- The ban on message text, tokens and keys in logs, traces and metrics stays in force without exception (`SEC-001`).
- Errors still reach the app as typed results with fixed texts. A new command that handles message text, a token or a key MUST have a test that its errors contain none of it.
- Time and load of a client command may be measured in tests, or in profile builds that are not released. `OPS-007` and `OPS-013` are unchanged.
- The rest of `WF-015` is unchanged: server endpoints, server workers and server push paths still need diagnostics and metrics.
- The change that creates `relay-observability` also decides which existing client code gets diagnostics. From then on `WF-015` applies to new client code.

On acceptance, `WF-015` gets one sentence that points here.

## Consequences

- **Positive:** The rules agree with each other and with the code. No new way for private text to reach a phone's log.
- **Negative:** A fault on a user's phone leaves no engine trace. It has to be reproduced from the shown error and the steps.

## Alternatives considered

- **Use `tracing` directly in `relay-core`:** Small and useful for finding faults, but it goes around the redaction helpers that `CE-004` requires.
- **Create `relay-observability` now:** Meets every rule, but nothing would read the diagnostics on a phone yet, and the server has its own instrumentation (ADR-028).
- **A waiver for each change:** Repeats the same exception for every new command and never settles it.

## Revisit when

- Client and server need the same redaction helpers (`ARC-018`).
- A fault on a phone can't be explained without a trace from the engine.
- The app gets a way to export diagnostics with the user's consent.

## Related rules

- `docs/governance/13_workflow.md` (`WF-015`)
- `docs/governance/06_client_engine.md` (`CE-004`)
- `docs/governance/02_architecture.md` (`ARC-018`)
- `docs/governance/09_security_privacy.md` (`SEC-001`)
- `docs/governance/10_testing_quality.md` (`TST-021`), `docs/governance/11_operations.md` (`OPS-007`, `OPS-013`)
- ADR-028, ADR-061
