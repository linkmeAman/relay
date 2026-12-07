# Bridge spike — Flutter ↔ Rust engine (REL-010)

## Goal
Flutter calls an async Rust function and receives a stream of events on a
physical Android device and an iOS device or simulator (doc 01 §4 Week 3,
`prj-docs/01_project_plan.md:94-100`).

## Exit criteria (REL-010, `docs/governance/12_release_gates.md:97`)
- Async Rust call invoked from Flutter returns a bounded event stream.
- `start(config)` idempotent across Flutter hot restarts (CE-005/CE-010).
- `pause()` / `resume()` work (CE-011, CE-012).
- No panic crosses the FFI boundary (CE-014).
- Tokio runtime ownership model selected (ADR-018): one runtime per process
  behind `EngineRuntime` (CE-005).
- Written notes linked in `docs/gates/G1.md` before `relay-core` /
  `relay-bridge` production code starts (DEC-018).

## Hypotheses
1. `flutter_rust_bridge`-owned runtime is simpler to integrate than an owned
   `EngineRuntime` (verify: frb version, generated-code drift CI).
2. `catch_unwind` guards at exported FFI entrypoints stop panics reaching Dart.
3. Hot restart re-inits the engine without leaking runtimes or sockets.

## Procedure
1. Add `relay-bridge` crate: `api.rs` with one async function + event stream
   (verify: workspace wiring in root `Cargo.toml`).
2. Generate Flutter bindings; call from a debug Flutter screen on Android +
   iOS simulator (verify: `flutter_rust_bridge` version and flags).
3. Hot-restart Flutter; assert single runtime handle, no duplicate tasks.
4. Toggle `pause()`/`resume()`; assert socket closed on pause, reconnect on
   resume.
5. Inject a panic inside a bridge call; assert Dart receives a typed error,
   no host crash (CE-014).
6. Record run logs: device, OS version, timestamps.

## Owner-only steps (cannot be agent-run)
- Physical iOS device + Apple Developer account; device provisioning
  (verify: exact portal flow). APNs key not needed for bridge.
- Physical Android device; debug sideload does not require Play publishing
  (verify).
- Xcode / Android Studio toolchain versions (verify).

## Risks and fallbacks
- Risk: `flutter_rust_bridge` runtime ownership conflicts with CE-005 single
  `EngineRuntime`. Fallback: explicit `EngineRuntime`-owned model; supersede
  ADR-018 as `Accepted` (DEC-019).
- Risk: FFI panic crashes the host. Fallback: panic guard at every exported
  entrypoint (CE-014).
- Risk: hot restart leaks runtimes/sockets. Fallback: idempotent `start`
  guard (CE-010).

## Time box
8 hours total (AI-accelerated: hours, not days). Stop at 8h, then re-plan or
accept a delayed ADR (DEC-020).

## verify marks
`flutter_rust_bridge` version, binding generation command, Xcode/Android SDK
versions — mark `verify`, never invent.

Notes template: see `docs/spikes/README.md` §Notes template (DEC-018).