# ADR-016: Receipts model

- **Status:** Accepted
- **Date:** 2026-12-07
- **Deciders:** project owner (G0 sign-off)

## Context

Per-message, per-device receipt rows create large write volume for little product value in 1:1 chat.

## Decision

As defined in section 3.3: delivery is device-acknowledged and surfaced at user level on the first acknowledgement; read is a monotonic per-user, per-conversation sequence cursor.

## Consequences

No per-device "delivered to which phone" detail; can be added from device cursors if ever needed.

## Alternatives considered

- **Per-message, per-device receipt rows:** Create large write volume for little product value in 1:1 chat.

## Revisit when

Not specified in source.

## Related rules

- `02_architecture.md`
- `04_backend.md`
- `05_protocol.md`
- `08_ui_design_and_decisions.md`
- `10_testing_quality.md`
- `12_release_gates.md`
