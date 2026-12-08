# Relay mobile app (`apps/mobile`)

Flutter Android/iOS client for Relay Increment 2a (account flows against repository interfaces; `APP3` wires `lib/bridge/generated/` into the `data/` repositories and drops the compiled `relay_bridge` shared library into `android/app/src/main/jniLibs/`).

Canonical `flutter_rust_bridge` codegen configuration lives in `crates/relay-bridge/flutter_rust_bridge.yaml`.

## Folder map

| Path | Responsibility |
|---|---|
| `lib/main.dart` | Bootstrap only (`EngineService` startup, `ProviderScope` overrides, `runApp`, `UIA-001`, `UIA-025`). |
| `lib/app/` | App composition (`app.dart`, `frb_engine_bridge.dart`, lifecycle observer) and single `go_router` instance with named route constants and session redirect guard (`router/`, `UIA-030`–`UIA-033`, `UIA-037`). |
| `lib/core/errors/` | Typed `RelayFailure` / `RelayErrorCode`, bridge error mapper, and user-facing error text mapping (`UID-041`). |
| `lib/core/l10n/` | English ARB template and generated `AppLocalizations` (`gen-l10n`; `UID-014`, `UID-015`). Every user-visible string lives here. |
| `lib/core/ui/` | Design tokens (`tokens/`), Material 3 light/dark `ThemeData` (`theme/`), localized timestamp formatting (`formatting/`), and shared `Relay*` widgets (`components/`, `UID-001`–`UID-006`). |
| `lib/bridge/generated/` | Generated `flutter_rust_bridge` Dart bindings (owned by `APP1`; never hand-edited, `UIA-016`). |
| `lib/services/engine/` | `EngineService` lifecycle, server-URL switching (`shutdown` + `start`), and `sessionStream` persistence (`UIA-036`, `CE-042`). |
| `lib/services/secure_storage/` | `flutter_secure_storage` wrapper for `StoredSession` and `serverUrl` (`UIA-036`, `UID-044`). |
| `lib/features/auth/` | Server URL, login, registration, email verification, forgot/reset password (`data/`, `application/`, `presentation/`). |
| `lib/features/settings/` | Signed-in settings tab: account card, `whoami`, active device list + revoke, handle lookup, sign out (`data/`, `application/`, `presentation/`). |
| `lib/features/chat/` | Chats list, new chat and conversation timeline on `ChatRepository`; the default repository throws `UnimplementedError` until the engine is wired (`data/`, `application/`, `presentation/`). |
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
flutter build apk --debug
./scripts/mobile-android.sh   # from repo root: builds jniLibs + APK, installs, reverses 8080, launches dev.relay.app
```

Run from repo root to verify Dart layer/token boundaries (`UIA-003`–`UIA-015`, `UID-006`):

```sh
python3 docs/governance/enforcement/scripts/check_dart_architecture.py apps/mobile/lib --package relay
```
