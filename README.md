# Relay

Relay is a reliable, performance-conscious, real-time communication platform for Android and iOS, built with a reusable Rust application core and a Rust backend ([project plan](prj-docs/01_project_plan.md), [AGENTS.md](AGENTS.md)). The initial product is one-to-one messaging with multi-device support per user, while keeping the architecture open for group conversations, desktop clients, media, and voice/video without building them early.

## Status

- **Current mobile version:** `0.4.1+6` ([`apps/mobile/pubspec.yaml`](apps/mobile/pubspec.yaml))
- **Available today:** email-code sign-up, verification, sign-in, and password reset; 1:1 messaging with delivered and read ticks, offline SQLCipher storage and cursor sync; device listing and revocation; blocking people; Campfire puzzles, including play without an account, fireside questions, reminders and saved messages; and signed Android release APKs published to the repository's GitHub Releases page (see [Android releases](docs/release.md)).

The [next-steps plan after PR #27](docs/plans/next-steps-2026-12-22.md) is a historical plan from 2026-12-22, kept for reference.

See [ideas](docs/ideas.md) for possible future improvements, not decisions.

## How it looks

<p>
<img src="apps/mobile/test/features/auth/presentation/goldens/screens/light_welcome_392x800.png" width="160" alt="Welcome page">
<img src="apps/mobile/test/features/chat/presentation/goldens/screens/light_chats_392x800.png" width="160" alt="List of chats">
<img src="apps/mobile/test/features/chat/presentation/goldens/screens/light_conversation_392x800.png" width="160" alt="Conversation">
<img src="apps/mobile/test/features/campfire/presentation/goldens/screens/light_campfire_board_392x800.png" width="160" alt="Campfire puzzle">
<img src="apps/mobile/test/features/reminders/presentation/goldens/screens/dark_reminders_392x800.png" width="160" alt="Reminders, dark">
</p>

Every page, light and dark: [pictures of the app](docs/screenshots/README.md).

## Repository layout

Full directory index: [docs/STRUCTURE.md](docs/STRUCTURE.md).

| Path | Purpose | Docs |
|---|---|---|
| `apps/mobile` | Flutter Android/iOS client (`dev.relay.app`) | [apps/mobile/README.md](apps/mobile/README.md) |
| `apps/cli` | Development terminal client (`relay-cli`) | [apps/cli/README.md](apps/cli/README.md) |
| `crates/*` | Reusable Rust crates (`relay-domain`, `relay-protocol`, `relay-storage`, `relay-sync`, `relay-network`, `relay-core`, `relay-bridge`) | [relay-core](crates/relay-core/README.md), [relay-bridge](crates/relay-bridge/README.md), [relay-sync](crates/relay-sync/README.md) |
| `server/relay-server` | Axum HTTP/WS server and PostgreSQL migrations | [server/relay-server/README.md](server/relay-server/README.md) |
| `infrastructure/` | Local Docker/Podman Compose stack (Postgres, Redis, Mailpit) | [infrastructure/docker/README.md](infrastructure/docker/README.md) |
| `docs/` | Architecture records, CI/release guides, dev walkthroughs, and governance rulebook | [docs/governance/00_README.md](docs/governance/00_README.md), [docs/adr/](docs/adr/) |
| `prj-docs/` | Read-only baseline project plan, architecture, stack, and layout specs | [prj-docs/01_project_plan.md](prj-docs/01_project_plan.md) |

## Prerequisites

Exact versions come from [`rust-toolchain.toml`](rust-toolchain.toml), [`Cargo.toml`](Cargo.toml), [`apps/mobile/pubspec.yaml`](apps/mobile/pubspec.yaml), and CI workflows ([`.github/workflows/mobile-ci.yml`](.github/workflows/mobile-ci.yml), [`.github/workflows/rust-ci.yml`](.github/workflows/rust-ci.yml)):

- **Rust:** `1.100.1` (`rustfmt`, `clippy`; edition `2024`, MSRV `1.100`).
- **Flutter / Dart:** Flutter `3.50.2` (`stable` channel), Dart SDK `^3.14.2`.
- **Containers:** Podman with `podman compose` (or `docker compose`) for local Postgres 17, Redis 7, Mailpit, and Linux golden verification.
- **Mobile native builds:** Android SDK + NDK `28.2.13676358`, `cargo-ndk` `4.1.2`, and targets `aarch64-linux-android`, `armv7-linux-androideabi`, `x86_64-linux-android`; iOS cross-compilation on macOS requires `aarch64-apple-ios` and `aarch64-apple-ios-sim`.
- **Optional tooling:** `sqlx-cli` `0.9.1` (`--no-default-features --features postgres,rustls`) for migrations and `.sqlx/` offline metadata checks, `flutter_rust_bridge_codegen` `2.13.0` when editing bridge APIs, and `cargo-deny` for dependency policy checks.

## Quick start

### 1. Run the server locally

Copy [`.env.example`](.env.example) to `.env` and replace the placeholder values (`RELAY_DEV_DB_PASSWORD`, `RELAY_DATABASE_URL`, `RELAY_SMTP_URL`, `RELAY_SMTP_FROM`, `RELAY_PUBLIC_BASE_URL`, `RELAY_TOKEN_KEYS_FILE`; never commit `.env`). Then start Postgres, Mailpit, migrations, and `relay-server` from the repo root:

```sh
cp .env.example .env
./scripts/dev.sh
```

`scripts/dev.sh` uses Podman/Docker Compose ([`infrastructure/docker/compose.yml`](infrastructure/docker/compose.yml)), generates a local signing key if missing, applies migrations, and runs `relay-server`. See [`server/relay-server/README.md`](server/relay-server/README.md) and [`infrastructure/docker/README.md`](infrastructure/docker/README.md) for service readiness checks and Mailpit capture details.

### 2. Run the CLI

Build or run `relay-cli` from the repo root, then point it at `<server address>` (see [`apps/cli/README.md`](apps/cli/README.md), [`docs/dev/increment-1a.md`](docs/dev/increment-1a.md), and [`docs/dev/increment-1b.md`](docs/dev/increment-1b.md)):

```sh
cargo build --offline -p relay-cli
./target/debug/relay server <server address>
./target/debug/relay help
```

To run the end-to-end throwaway Podman + CLI chat smoke test:

```sh
./scripts/smoke-increment-1b.sh
```

### 3. Run the mobile app (Android)

`flutter build apk` does not compile the Rust core. Build `librelay_bridge.so` with `cargo ndk` first, then build the Flutter APK (see [`apps/mobile/README.md`](apps/mobile/README.md)):

```sh
cargo ndk -t arm64-v8a -o apps/mobile/android/app/src/main/jniLibs build -p relay-bridge
(cd apps/mobile && flutter pub get --offline && flutter build apk --debug)
```

Or use the helper script from the repo root to build, install over `adb`, forward the dev port, and launch `dev.relay.app` (pass `--no-install` to stop after building the APK):

```sh
./scripts/mobile-android.sh
```

See the [changelog](CHANGELOG.md) for release history.

## Tests and checks

See [`docs/ci.md`](docs/ci.md) for the full PR and post-merge CI matrix.

### Rust

```sh
SQLX_OFFLINE=true cargo fmt --all --check
SQLX_OFFLINE=true cargo clippy --workspace --all-targets --locked -- -D warnings
SQLX_OFFLINE=true cargo test --workspace --locked
```

### Flutter and Linux goldens

Run Flutter checks from `apps/mobile/`:

```sh
(
  cd apps/mobile
  flutter pub get --enforce-lockfile
  dart format --output=none --set-exit-if-changed lib/app lib/core lib/features lib/services lib/main.dart test
  flutter analyze
  flutter test
)
```

Linux renders and owns UI golden baselines. Verify them in Podman from `apps/mobile/`:

```sh
(cd apps/mobile && bash tool/linux-goldens.sh --verify)
```

### Governance checks

Run from the repository root (documented in [`docs/governance/enforcement/README.md`](docs/governance/enforcement/README.md); see also [`scripts/test.sh`](scripts/test.sh)):

```sh
python3 -m unittest discover -s docs/governance/enforcement/scripts -p 'test_*.py'
python3 docs/governance/enforcement/scripts/check_rules_format.py docs/governance
python3 docs/governance/enforcement/scripts/check_protected_paths.py origin/main
python3 docs/governance/enforcement/scripts/check_commit_messages.py origin/main..HEAD
python3 docs/governance/enforcement/scripts/check_todos.py
python3 docs/governance/enforcement/scripts/check_screenshots.py
python3 docs/governance/enforcement/scripts/check_secrets.py
python3 docs/governance/enforcement/scripts/check_protocol_fixtures.py
python3 docs/governance/enforcement/scripts/check_sqlx_offline.py
cargo metadata --format-version 1 | python3 docs/governance/enforcement/scripts/check_architecture.py
cargo deny check
python3 docs/governance/enforcement/scripts/check_dart_architecture.py apps/mobile/lib --package relay
```

## Releases

- Pipeline and version bumping: [`docs/release.md`](docs/release.md)
- Keystore setup, tag verification, and APK checksum verification: [`docs/release-signing.md`](docs/release-signing.md)
- Manual two-phone release QA checklist: [`docs/qa/phone-test.md`](docs/qa/phone-test.md)

## Contributing

- **Branch and PR only:** work on short-lived branches (`feat/`, `fix/`, `chore/`, `docs/`, `spike/`) and merge to `main` via reviewed squash-merge PRs; never push directly to `main` ([`13_workflow.md`](docs/governance/13_workflow.md)). Complete [`.github/pull_request_template.md`](.github/pull_request_template.md) on every PR.
- **Commit format:** Conventional Commits `<type>(<scope>): <summary> (<rule-or-ADR-IDs>)` using allowed types `feat`, `fix`, `chore`, `docs`, `refactor`, `test`, `ci`, citing the governing rule or ADR IDs.
- **ADRs:** architecture-significant changes require an `Accepted` ADR in [`docs/adr/`](docs/adr/) before implementation; draft new proposals using [`docs/adr/ADR-000-template.md`](docs/adr/ADR-000-template.md) with `Status: Proposed` (only the project owner sets an ADR to `Accepted`).
- **Protected files & rules:** read [`AGENTS.md`](AGENTS.md) and [`docs/governance/00_README.md`](docs/governance/00_README.md) before editing; never edit `prj-docs/` or generated bridge files.
