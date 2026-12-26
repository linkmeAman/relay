# relay-bridge

Thin Flutter facade over relay-core (ARC-009, CE-014..CE-018). The pinned FRB 2.13.0 is the bridge dependency already selected by ADR-018 and the bridge spike; it is the only crate that depends on flutter_rust_bridge. Existing architecture and cargo-deny owner lists already include both new crates, so those policies need no edits.

| Folder/file | Responsibility |
|---|---|
| `src/lib.rs` | Public account API and generated-handler integration. |
| `src/api/mod.rs` | BridgeError and synchronous/asynchronous panic guards with tests. |
| `src/api/engine.rs` | Start, pause, resume, begin/status shutdown, and configuration DTO. |
| `src/api/account.rs` | Account calls, bridge-safe DTO mapping, and session stream. |
| `src/api/chat.rs` | Chat configuration, SQLite queries, send commands, and chat DTOs. |
| `src/api/draft.rs` | Open, save and send a chat's unsent text for its one owner (ADR-061). |
| `src/handler.rs` | Custom BaseAsyncRuntime and executor on the EngineRuntime pool. |
| `src/frb_generated.rs` | Generated Rust codecs and FFI dispatch; never edit manually. |
| `flutter_rust_bridge.yaml` | Canonical codegen configuration. |
| `rustfmt.toml` | Keeps FRB's formatter output consistent with workspace Rust 2024 formatting. |
| `../../apps/mobile/lib/bridge/generated/` | Generated Dart API/codecs; APP2 supplies the Flutter scaffold. |
| `../../apps/mobile/lib/bridge/generated/api/` | Generated account DTOs/commands and engine lifecycle facade. |

APP1 supplies only generated mobile bindings; never edit them manually. APP2 owns the Flutter Android scaffold, features, secure-storage service, build script, app tests, and mobile README. No pubspec or runnable Flutter app is delivered by APP1; the canonical codegen config is `flutter_rust_bridge.yaml` in this crate.

Call `engineStart` synchronously before account operations. The lifecycle calls (`engineStart`, `enginePause`, `engineResume`, `engineBeginShutdown`, `engineShutdownStatus`) are synchronous (`src/api/engine.rs:1`): `engineBeginShutdown` starts shutdown on a dedicated OS thread and returns at once so the UI thread never blocks on cleanup, while `engineShutdownStatus` reads its state without waiting. Async account calls run on the core's two-worker runtime; FRB's default Tokio runtime and normal-call thread pool are never created (`src/handler.rs:1`). Native FRB JoinHandles are supervised through the core's JoinSet with abort-on-drop and completion acknowledgement (`../relay-core/src/runtime.rs:196`).

The application service owns retries and sessions; bridge methods only delegate and map values. Caught entrypoint panics become `BridgeError { code: "internal", message: "an internal error occurred" }`; server errors retain their catalogued code and fixed safe text (`src/api/mod.rs:15`). If the OS cannot create the runtime before dispatch, the executor reports FRB's generic exception with only `internal`; it cannot construct an async typed result without a runtime. No panic or secret payload is emitted by this fallback (`src/handler.rs:93`).

`accountLogin` and `accountRestore` return `StoredSession` only for secure storage. `accountWhoami` has no tokens. `sessionStream` exposes a flat `{kind, session}` DTO: `rotated` carries a stored session; `signedOut` carries null. relay-core retains its typed `SessionEvent::{Rotated, SignedOut}`. This representation avoids Freezed, which FRB requires for payload enums and which is not in the approved Dart dependency list (`src/api/account.rs:73`). One watch value is pending; replacing a listener cancels its predecessor. The platform service must cancel obsolete Dart subscriptions and persist rotations before subsequent app actions (CE-016, CE-042).

The refresh response omits the newly rotated session ID; see the [core metadata limitation](../relay-core/README.md).

After `engineStart`, call `chatConfigure(dataDir, dbKey)` with the app's private data directory and its secure-storage key (exactly 32 bytes). `EngineConfig` stays unchanged. Rust retains the key only in memory, lazily opens `<dataDir>/relay-<userId>.db` with recovery after sign-in, and clears chat configuration on shutdown (`../relay-core/src/chat_runtime.rs:11`, `:53`, `:67`; `../relay-core/src/runtime.rs:293`). Recovery runs under an owned mutex guard that survives cancellation; because the existing `StoreHandle` exposes only `open`, recovery closes its connection before that handle opens it (`../relay-core/src/chat_runtime.rs:91`).

`chatConversations`, `chatRefreshConversations`, `chatOpenDirect`, `chatMessages`, `chatSend`, and `chatPending` delegate to core use cases. History uses an optional sequence cursor; confirmed bodies decode UTF-8 lossily, parked bodies are empty, and pending statuses are `pending`/`failed` (`src/api/chat.rs:43`, `:70`, `:118`). Account switches and reconfiguration wait for active bridge chat commands, and for `draftOpen`, `draftSave` and `draftSend` only until they have their service; sender identity comes from that same scope. The core's tracked session watcher drops its cached service on sign-out or identity change, preserving ordinary credential refreshes (`src/api/chat.rs:99`; `../relay-core/src/chat_runtime.rs:39`, `:130`). Direct Rust callers must finish using a returned chat handle before switching accounts. Live change streams are CE4b; Flutter repository/key custody wiring is APP4.

CE4a checks: `configuration_session_account_paths_and_logout` covers configuration, key length, availability, per-user paths, queue isolation, interrupted recovery, and wrong-key refusal; `runtime_requires_configuration_and_sign_in_and_clears_on_shutdown` covers runtime hooks/restart. Bridge tests cover sender identity, lossy/parked bodies, pending statuses, and account-switch serialization (`src/api/chat.rs`, `../relay-core/src/chat_runtime.rs`, `../relay-core/tests/chat_runtime.rs`).

Generate from this directory with the pinned executable (the same command/config will be used by APP2):

```sh
CARGO_NET_OFFLINE=true /Users/tr/Documents/relay-captain/bin/flutter_rust_bridge_codegen generate --config-file flutter_rust_bridge.yaml
```

Before APP2 creates pubspec.yaml, codegen requires a temporary manifest at `apps/mobile/pubspec.yaml` with `name: relay` and `dependencies: {flutter_rust_bridge: 2.13.0}`. Remove that temporary manifest after codegen; it is not an app scaffold. In this sandbox, prepend `/Users/tr/develop/flutter/bin/cache/dart-sdk/bin` to PATH to invoke Dart directly without Flutter-launcher SDK writes. Dependency checks/build_runner/dart-fix/Dart formatting are disabled while the Flutter package is absent; Rust formatting is part of codegen. Generated bindings are committed and checked for deterministic regeneration (CE-017, WF-027).

```sh
cargo clippy --offline --locked -p relay-core -p relay-bridge --all-targets -- -D warnings
cargo test --offline --locked -p relay-core -p relay-bridge
```

Panic/redaction checks: `sync_panic_becomes_flat_internal_error`, `async_panic_after_yield_becomes_internal_error`, `stored_session_debug_redacts_refresh_and_invalid_ids_are_typed`. Generated glue alone is exempt from panic/unwrap lint checks; all handwritten modules forbid unsafe and deny panicking unwraps. FRB's Rust/Dart version is pinned to 2.13.0; offline dependency policy checks cover licenses, bans, and sources. Advisory locking and Android/iOS device/build validation remain captain/APP2 gates, not claims made by this crate.
