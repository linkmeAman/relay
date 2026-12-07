# Build spike — Android/iOS cross-compile with SQLCipher (REL-012, REL-013)

## Goal
Rust cross-compiles for Android and iOS targets in CI, including SQLCipher,
and the Tokio runtime ownership choice is recorded in ADR-018 as `Accepted`
(doc 01 §4 Week 3, `prj-docs/01_project_plan.md:94-100`; doc 03 §10).

## Exit criteria (REL-012, `docs/governance/12_release_gates.md:113`;
REL-013, `:121`)
- CI cross-compiles client engine crates incl. SQLCipher for Android +
  iOS targets without errors.
- Build spike notes linked in `docs/gates/G1.md`.
- ADR-018 confirmed or superseded as `Accepted` with the runtime ownership
  model behind `EngineRuntime` (CE-005; DEC-019).

## Hypotheses
1. Targets install offline: `aarch64-linux-android`, `armv7-linux-androideabi`,
   `x86_64-linux-android`, `aarch64-apple-ios`, `x86_64-apple-ios`
   (verify: cached rustup targets).
2. SQLCipher via `rusqlite` `bundled-sqlcipher` cross-links for mobile
   targets (verify: linker flags; OpenSSL not required).
3. macOS runner with Xcode available for iOS targets in CI
   (verify: `gate-w0.sh` / CI job).

## Procedure
1. `rustup target add <each triple>` (verify: exact triples).
2. Add Android NDK + Xcode toolchain paths to CI (verify: versions).
3. `cargo check --target <triple> --release` for client crates
   (verify: workspace members).
4. `cargo build --target <triple>` with SQLCipher feature; inspect binary
   size + symbols (verify: flags).
5. Record CI run URL or local run log per target.

## Owner-only steps
- macOS machine with Xcode for iOS targets (verify: Xcode version).
- Android NDK license acceptance (verify).
- CI `mobile-cross-compile` job wiring (gate G1, captain-owned — verify).

## Risks and fallbacks
- Risk: SQLCipher C toolchain fails to cross-link. Fallback: vendor prebuilt
  `sqlite3`, or defer SQLCipher to Phase 2 (needs a decision — not accepted
  yet; do not invent).
- Risk: no macOS CI runner. Fallback: local macOS build log as evidence.
- Risk: target missing offline. Fallback: stop and ask — no new crates
  outside CONTEXT §3 (offline build fails anyway).

## Time box
6 hours total. Stop at 6h; DEC-020 re-plan on failure.

## verify marks
rustup triples, NDK version, Xcode version, cargo feature names, CI runner —
mark `verify`, never invent.

Notes template: see `docs/spikes/README.md` §Notes template (DEC-018).