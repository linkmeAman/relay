# Relay mobile app (`apps/mobile`)

Flutter Android/iOS client for Relay. Every feature's `data/` repository is bridge-backed: `lib/app/bootstrap.dart` overrides the auth, chat, devices, profile and settings repository providers with the `Bridge*Repository` implementations over `lib/bridge/generated/`, which call the compiled `relay_bridge` shared library in `android/app/src/main/jniLibs/`.

Navigation is a single stack with chats as home (ADR-030 §5): no bottom navigation bar; the Chats app bar opens the "You" hub (profile, devices, settings, sign out) and an extended FAB starts a new chat. The approved v2 design specs the code cites as `design/10`–`design/16` are in [`docs/design/v2/`](../../docs/design/v2/).

Canonical `flutter_rust_bridge` codegen configuration lives in `crates/relay-bridge/flutter_rust_bridge.yaml`.

## Folder map

| Path | Responsibility |
|---|---|
| `lib/main.dart` | Bootstrap only (`EngineService` startup, `ProviderScope` overrides, `runApp`, `UIA-001`, `UIA-025`). |
| `lib/app/` | App composition (`app.dart`, `bootstrap.dart` provider overrides, `frb_engine_bridge.dart`, lifecycle observer) and the single `go_router` instance with named route constants and session redirect guard (`router/`, `UIA-030`–`UIA-033`, `UIA-037`). |
| `lib/core/errors/` | Typed `RelayFailure` / `RelayErrorCode`, bridge error mapper, and user-facing error text mapping (`UID-041`). |
| `lib/core/l10n/` | English ARB template and generated `AppLocalizations` (`gen-l10n`; `UID-014`, `UID-015`). Every user-visible string lives here. |
| `lib/core/ui/` | Design tokens (`tokens/`), Material 3 light/dark `ThemeData` (`theme/`), localized timestamp formatting (`formatting/`), and shared `Relay*` widgets (`components/`, `UID-001`–`UID-006`). |
| `lib/bridge/generated/` | Generated `flutter_rust_bridge` Dart bindings (owned by `APP1`; never hand-edited, `UIA-016`). |
| `lib/services/engine/` | `EngineService` lifecycle, server-URL switching (`shutdown` + `start`), and `sessionStream` persistence (`UIA-036`, `CE-042`). |
| `lib/services/updates/` | Update download and state platform adapter (`ADR-074`, `UIA-036`). |
| `lib/services/secure_storage/` | `flutter_secure_storage` wrapper for `StoredSession`, `serverUrl` and the database key (`UIA-036`, `UID-044`). App state holds only the credential-free `SessionIdentity`. |
| `lib/features/auth/` | Server URL, login, registration, email verification, forgot/reset password (`data/`, `application/`, `presentation/`). |
| `lib/features/profile/` | The "You" hub opened from the Chats app bar: account card and links to devices, settings and sign out. |
| `lib/features/devices/` | Active device list and revoke. |
| `lib/features/settings/` | Settings: the read-only server address, app version, licenses and technical ids. |
| `lib/features/chat/` | Chats list (home), new chat and conversation timeline on `ChatRepository`; `bootstrap.dart` binds `BridgeChatRepository` over the Rust engine (the provider's default placeholder only serves tests that override it) (`data/`, `application/`, `presentation/`). |
| `lib/core/validation/` | Server-matched field rules shared by the auth forms (`APP3` §4). |
| `test/` | Unit, secure-storage, router, and widget tests mirroring `lib/` (`UIA-042`). |
| `android/`, `ios/` | Platform shells (`dev.relay.app`, label `Relay`; cleartext HTTP enabled only in `android/app/src/debug/AndroidManifest.xml`, `CE-048`). |

## Commands

Run from `apps/mobile` (or pass `--pub-cache` / `PUB_CACHE` if your `$HOME` differs from `/Users/tr`):

```sh
flutter pub get --offline
flutter gen-l10n
flutter analyze
dart format --output=none --set-exit-if-changed lib/app lib/core lib/features lib/services lib/main.dart test
flutter test
```

### Android build: compile the Rust library first

`flutter build apk` does not build `relay_bridge`; the app loads `librelay_bridge.so` from `apps/mobile/android/app/src/main/jniLibs/` at startup. From the repo root, build the library before the APK:

```sh
cargo ndk -t arm64-v8a -o apps/mobile/android/app/src/main/jniLibs build -p relay-bridge
(cd apps/mobile && flutter build apk --debug)
```

`./scripts/mobile-android.sh` (from repo root) runs both steps and then installs the APK, reverses `tcp:8080`, and launches `dev.relay.app`; pass `--no-install` to stop after the APK. If the library step is skipped the APK still builds, but startup shows "Relay couldn't start" with `dlopen failed: library "librelay_bridge.so" not found` (`APP3`, `CE-017`).

Release builds run the same library step for `arm64-v8a`, `armeabi-v7a`, and `x86_64` (`.github/workflows/release-android.yml`).

Run from repo root to verify Dart layer/token boundaries (`UIA-003`–`UIA-015`, `UID-006`):

```sh
python3 docs/governance/enforcement/scripts/check_dart_architecture.py apps/mobile/lib --package relay
```
