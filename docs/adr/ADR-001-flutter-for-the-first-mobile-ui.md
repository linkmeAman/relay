# ADR-001: Flutter for the first mobile UI

- **Status:** Accepted
- **Date:** 2026-12-07
- **Deciders:** project owner (G0 sign-off)

## Context

Mature cross-platform UI and tooling lets the project focus on Rust systems engineering without making mobile UI maturity the first major risk.

## Decision

Use Flutter for Android and iOS UI, with Rust behind a narrow FFI boundary.

## Consequences

Dart remains in the codebase; generated bridge code needs maintenance; some capabilities (secure storage, push) need Dart or native Kotlin/Swift integration.

## Alternatives considered

Not recorded in source.

## Revisit when

A strong requirement for fully native UI appears or Flutter becomes a demonstrated limitation.

## Related rules

- `01_decision_governance.md`
- `08_ui_design_and_decisions.md`
