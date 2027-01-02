# Flutter UI structure

**Scope:** Flutter mobile application structure, dependency boundaries, state, navigation, platform integration, and tests.

```text
apps/mobile/lib/
  main.dart                 # engine handle, ProviderScope, runApp
  app/                      # App widget, router/, theme wiring, lifecycle observer
  core/
    ui/                     # tokens/, theme/, components/ (Relay* widgets)
    l10n/                   # ARB files (gen-l10n)
    errors/                 # engine error to user-facing message mapping
  bridge/generated/         # generated flutter_rust_bridge output only
  services/                 # secure storage, push, lifecycle platform adapters
  features/<feature>/       # auth, chat, devices, profile, settings
    data/                   # bridge repositories and DTO mapping
    application/            # Riverpod providers, notifiers, immutable view state
    presentation/screens/   # route-level widgets
    presentation/widgets/   # feature-local widgets
```

| Layer | Folder | Responsibility | May import | Must not import |
|---|---|---|---|---|
| Bootstrap | `main.dart` | Initialize engine, ProviderScope, runApp | app, bridge, services | bridge outside bootstrap |
| App | `app/` | App, router, theme, lifecycle observer | core, services, feature public screens, bridge for bootstrap | bridge outside bootstrap |
| Design system | `core/ui/` | Tokens, theme, shared components | Flutter and other core code | app, features |
| Localization | `core/l10n/` | ARB and generated localization | Flutter and other core code | app, features |
| Errors | `core/errors/` | Map engine errors to messages | core | app, features |
| Platform | `services/` | Interfaces and platform adapters | platform packages, core | app, features, bridge |
| Generated bridge | `bridge/generated/` | Generated bridge bindings | generated dependencies | hand-written edits |
| Data | `features/*/data/` | Bridge repositories, DTO mapping | bridge, core, services | presentation, Flutter material/widgets, other features |
| Application | `features/*/application/` | Providers, notifiers, view state | own data, core, services | presentation, Flutter material/widgets, bridge, other features |
| Presentation | `features/*/presentation/` | Screens and feature widgets | own application, core, Flutter | data, bridge, services, other features |

## Layout and imports

### UIA-001 — Bootstrap responsibilities
- **Level:** MUST
- **Rule:** `main.dart` MUST initialize the engine handle and `ProviderScope` and call `runApp`; app composition MUST live in `app/`.
- **Why:** Keeps bootstrap separate from application UI.
- **Source:** GOV; ADR-021
- **Enforced by:** review:Does main.dart contain only bootstrap responsibilities?
- **Gate:** G6

### UIA-002 — Feature layout
- **Level:** MUST
- **Rule:** The feature folders MUST be `auth`, `chat`, `devices`, `profile`, `settings` (ADR-030), `taste` (ADR-066), `campfire` (ADR-076), `reminders` (ADR-077), and `arena` (ADR-085); each new feature MUST use `data/`, `application/`, and `presentation/` and own its routes.
- **Why:** Keeps features discoverable and independently structured.
- **Source:** GOV; doc 04 §1; ADR-030; ADR-066; ADR-076; ADR-077; ADR-085
- **Enforced by:** review:Does each feature use the three layers and own its routes?
- **Gate:** G6

### UIA-003 — Presentation excludes data
- **Level:** MUST NOT
- **Rule:** Feature `presentation/` MUST NOT import any `data/` layer.
- **Why:** Screens consume application state rather than repositories.
- **Source:** GOV
- **Enforced by:** ci:check_dart_architecture.py
- **Gate:** G6

### UIA-004 — Presentation excludes bridge
- **Level:** MUST NOT
- **Rule:** Feature `presentation/` MUST NOT import `bridge/`.
- **Why:** Generated bindings stay behind repositories.
- **Source:** GOV
- **Enforced by:** ci:check_dart_architecture.py
- **Gate:** G6

### UIA-005 — Presentation excludes services
- **Level:** MUST NOT
- **Rule:** Feature `presentation/` MUST NOT import `services/`.
- **Why:** Platform adapters are injected below presentation.
- **Source:** GOV
- **Enforced by:** ci:check_dart_architecture.py
- **Gate:** G6

### UIA-006 — Application excludes widget libraries
- **Level:** MUST NOT
- **Rule:** Feature `application/` MUST NOT import `package:flutter/material.dart` or `package:flutter/widgets.dart`; `foundation.dart` is allowed.
- **Why:** State remains independent of widgets.
- **Source:** GOV
- **Enforced by:** ci:check_dart_architecture.py
- **Gate:** G6

### UIA-007 — Data excludes widget libraries
- **Level:** MUST NOT
- **Rule:** Feature `data/` MUST NOT import `package:flutter/material.dart` or `package:flutter/widgets.dart`; `foundation.dart` is allowed.
- **Why:** Repositories remain independent of widgets.
- **Source:** GOV
- **Enforced by:** ci:check_dart_architecture.py
- **Gate:** G6

### UIA-008 — Application excludes presentation
- **Level:** MUST NOT
- **Rule:** Feature `application/` MUST NOT import `presentation/`.
- **Why:** Dependencies point away from presentation.
- **Source:** GOV
- **Enforced by:** ci:check_dart_architecture.py
- **Gate:** G6

### UIA-009 — Data excludes presentation
- **Level:** MUST NOT
- **Rule:** Feature `data/` MUST NOT import `presentation/`.
- **Why:** Repositories do not depend on screens.
- **Source:** GOV
- **Enforced by:** ci:check_dart_architecture.py
- **Gate:** G6

### UIA-010 — Features are isolated
- **Level:** MUST NOT
- **Rule:** A feature MUST NOT import another feature; shared code MUST move to `core/` and navigation MUST use route names.
- **Why:** Avoids cross-feature coupling.
- **Source:** GOV
- **Enforced by:** ci:check_dart_architecture.py
- **Gate:** G6

### UIA-011 — Core excludes features
- **Level:** MUST NOT
- **Rule:** `core/` MUST NOT import `features/`.
- **Why:** Shared code cannot depend on a feature.
- **Source:** GOV
- **Enforced by:** ci:check_dart_architecture.py
- **Gate:** G6

### UIA-012 — Core excludes app
- **Level:** MUST NOT
- **Rule:** `core/` MUST NOT import `app/`.
- **Why:** Shared code cannot depend on app composition.
- **Source:** GOV
- **Enforced by:** ci:check_dart_architecture.py
- **Gate:** G6

### UIA-013 — Services exclude features
- **Level:** MUST NOT
- **Rule:** `services/` MUST NOT import `features/`.
- **Why:** Platform adapters remain reusable.
- **Source:** GOV
- **Enforced by:** ci:check_dart_architecture.py
- **Gate:** G6

### UIA-014 — Services exclude app
- **Level:** MUST NOT
- **Rule:** `services/` MUST NOT import `app/`.
- **Why:** Platform adapters do not depend on composition.
- **Source:** GOV
- **Enforced by:** ci:check_dart_architecture.py
- **Gate:** G6

### UIA-015 — Bridge import boundary
- **Level:** MUST
- **Rule:** Dart code MUST NOT import `bridge/` outside `features/*/data/**`, `main.dart`, and `app/` bootstrap.
- **Why:** Concentrates bridge access at the boundary.
- **Source:** GOV; doc 02 §2
- **Enforced by:** ci:check_dart_architecture.py
- **Gate:** G6

### UIA-016 — Generated bridge ownership
- **Level:** MUST NOT
- **Rule:** `bridge/generated/` MUST NOT contain hand-edited code; bridge output MUST be regenerated and checked for drift in CI.
- **Why:** Generated bindings must remain reproducible.
- **Source:** doc 04 §3; doc 04 §4
- **Enforced by:** ci:bridge-codegen-drift
- **Gate:** G5

## State and repositories

### UIA-017 — Domain logic belongs in Rust
- **Level:** MUST NOT
- **Rule:** Dart MUST NOT implement ordering, deduplication, receipts, or synchronization logic; these MUST remain in the Rust engine.
- **Why:** One engine owns domain behavior.
- **Source:** doc 02 §2; GOV
- **Enforced by:** review:Are ordering, deduplication, receipts and sync implemented in Rust?
- **Gate:** G6

### UIA-018 — Map bridge DTOs in data
- **Level:** MUST
- **Rule:** Feature `data/` MUST map bridge DTOs to immutable feature models, using sealed classes or records without requiring freezed.
- **Why:** Presentation consumes feature models rather than bridge types.
- **Source:** GOV
- **Enforced by:** review:Does data map bridge DTOs to immutable feature models?
- **Gate:** G6

### UIA-019 — Immutable view state
- **Level:** MUST
- **Rule:** View state MUST be immutable, using sealed classes or records, and MUST NOT expose mutable public fields.
- **Why:** State transitions remain observable and predictable.
- **Source:** GOV; ADR-021
- **Enforced by:** review:Are view states immutable without mutable public fields?
- **Gate:** G6

### UIA-020 — Provider placement
- **Level:** MUST
- **Rule:** Feature providers and notifiers MUST be declared in `application/`; repository providers MUST be declared in `data/`.
- **Why:** Keeps state and repository construction in their owning layers.
- **Source:** GOV; ADR-021
- **Enforced by:** review:Are providers declared in their assigned layers?
- **Gate:** G6

### UIA-021 — Notifiers exclude widgets
- **Level:** MUST NOT
- **Rule:** Notifiers MUST NOT import widgets.
- **Why:** State transitions can be tested without widget dependencies.
- **Source:** GOV; ADR-021
- **Enforced by:** review:Do notifier imports exclude widgets?
- **Gate:** G6

### UIA-022 — Watch during build
- **Level:** MUST
- **Rule:** Widgets MUST use `ref.watch` in build methods and `ref.read` only in callbacks.
- **Why:** Subscriptions track state during rendering.
- **Source:** GOV; ADR-021
- **Enforced by:** review:Are watch and read used in the specified contexts?
- **Gate:** G6

### UIA-023 — Narrow message-list rebuilds
- **Level:** MUST
- **Rule:** Message lists MUST use `select()` to subscribe only to state needed by the consuming widget.
- **Why:** Limits unnecessary list rebuilds.
- **Source:** GOV; ADR-021
- **Enforced by:** review:Do message-list subscriptions use select to narrow rebuilds?
- **Gate:** G6

### UIA-024 — Screen state lifetime
- **Level:** MUST
- **Rule:** Screen-scoped state MUST use `autoDispose` by default; any `keepAlive` use MUST have a written reason in the PR.
- **Why:** Avoids retaining screen state without justification.
- **Source:** GOV; ADR-021
- **Enforced by:** review:Is screen state auto-disposed or is keepAlive justified in the PR?
- **Gate:** G6

### UIA-025 — Provider overrides
- **Level:** MUST
- **Rule:** Provider overrides MUST occur only in `main.dart` and tests.
- **Why:** Keeps composition and test substitution explicit.
- **Source:** GOV; ADR-021
- **Enforced by:** review:Are provider overrides confined to main.dart and tests?
- **Gate:** G6

### UIA-026 — No global mutable service locator
- **Level:** MUST NOT
- **Rule:** Dart MUST NOT use global mutable singletons or `get_it`.
- **Why:** Dependencies remain explicit and replaceable.
- **Source:** GOV; ADR-021
- **Enforced by:** review:Are global mutable singletons and get_it absent?
- **Gate:** G6

### UIA-027 — Changed notification data flow
- **Level:** MUST
- **Rule:** The engine MUST write SQLite and emit bounded coarse changed notifications; the data repository MUST re-query and providers MUST rebuild from the result.
- **Why:** SQLite remains the source of UI state.
- **Source:** doc 02 §2; ADR-018; GOV
- **Enforced by:** test:changed-notification-requery
- **Gate:** G6

### UIA-028 — No extra server-state cache
- **Level:** MUST NOT
- **Rule:** UI code MUST NOT cache server state outside providers.
- **Why:** Prevents competing UI state copies.
- **Source:** doc 02 §2; GOV
- **Enforced by:** review:Is server state held only by providers on the UI side?
- **Gate:** G6

### UIA-029 — History pagination
- **Level:** MUST
- **Rule:** Message history pagination MUST pass a conversation sequence cursor through the repository.
- **Why:** History ordering uses the conversation sequence.
- **Source:** doc 02 §3.2; doc 03 §4; GOV
- **Enforced by:** test:history-sequence-pagination
- **Gate:** G6

## Navigation and platform

### UIA-030 — Single router
- **Level:** MUST
- **Rule:** The app MUST define one `go_router` router in `app/router/`.
- **Why:** Centralizes route composition.
- **Source:** GOV; ADR-021
- **Enforced by:** review:Is exactly one router defined in app/router?
- **Gate:** G6

### UIA-031 — Named route constants
- **Level:** MUST
- **Rule:** Route names and paths MUST be constants.
- **Why:** Keeps navigation and deep links consistent.
- **Source:** GOV; ADR-021
- **Enforced by:** review:Are route names and paths constants?
- **Gate:** G6

### UIA-032 — Route screens
- **Level:** MUST
- **Rule:** Each route-level widget MUST live in its feature `presentation/screens/`.
- **Why:** Makes screen ownership explicit.
- **Source:** GOV
- **Enforced by:** review:Is each route-level widget in presentation/screens?
- **Gate:** G6

### UIA-033 — Session redirect
- **Level:** MUST
- **Rule:** The router MUST use an auth redirect guard driven by a session-state provider.
- **Why:** Keeps navigation aligned with authentication state.
- **Source:** GOV; ADR-021
- **Enforced by:** test:auth-redirect
- **Gate:** G6

### UIA-034 — Push deep link
- **Level:** MUST
- **Rule:** Push taps MUST navigate using the deep link `/conversations/:conversationId`.
- **Why:** Gives push navigation a stable route.
- **Source:** GOV; ADR-021
- **Enforced by:** test:push-conversation-deep-link
- **Gate:** G6

### UIA-035 — No anonymous Navigator routes
- **Level:** MUST NOT
- **Rule:** Navigation MUST NOT use `Navigator.push` with anonymous routes; feature navigation MUST use route names.
- **Why:** Keeps navigation within the router contract.
- **Source:** GOV; ADR-021
- **Enforced by:** review:Are anonymous Navigator.push routes absent and feature routes named?
- **Gate:** G6

### UIA-036 — Platform interfaces
- **Level:** MUST
- **Rule:** Secure storage, push registration, and lifecycle platform adapters MUST be behind Dart interfaces in `services/` and injected via providers.
- **Why:** Platform behavior can be substituted at the boundary.
- **Source:** doc 02 §7; GOV
- **Enforced by:** review:Are the three platform adapters interface-backed and provider-injected?
- **Gate:** G6

### UIA-037 — Lifecycle ownership
- **Level:** MUST
- **Rule:** Only the app-level lifecycle observer MUST call engine `pause()` and `resume()`.
- **Why:** One observer controls engine lifecycle transitions.
- **Source:** ADR-018; GOV
- **Enforced by:** review:Is the app-level lifecycle observer the only pause/resume caller?
- **Gate:** G6

## Test structure

### UIA-038 — Notifier unit tests
- **Level:** MUST
- **Rule:** Notifier unit tests MUST use faked repositories and MUST NOT call the bridge.
- **Why:** State transitions are tested independently of FFI.
- **Source:** GOV; doc 01 §6
- **Enforced by:** review:Do notifier unit tests use repository fakes without bridge calls?
- **Gate:** G6

### UIA-039 — Screen widget states
- **Level:** MUST
- **Rule:** Every screen MUST have widget tests for loading, empty, error, and data states.
- **Why:** Covers the screen states users encounter.
- **Source:** GOV; doc 01 §6
- **Enforced by:** review:Does each screen test loading, empty, error and data?
- **Gate:** G6

### UIA-040 — Design-system goldens
- **Level:** MUST
- **Rule:** `core/ui/` components MUST have golden tests.
- **Why:** Detects unintended shared visual changes.
- **Source:** GOV; doc 01 §6
- **Enforced by:** review:Do core/ui components have golden tests?
- **Gate:** G6

### UIA-041 — End-to-end integration tests
- **Level:** MUST
- **Rule:** End-to-end mobile flows MUST use `integration_test`.
- **Why:** Exercises complete flows at the app boundary.
- **Source:** GOV; doc 01 §6
- **Enforced by:** review:Are end-to-end mobile flows covered by integration_test?
- **Gate:** G6

### UIA-042 — Mirror test folders
- **Level:** MUST
- **Rule:** `apps/mobile/test/` MUST mirror the corresponding `lib/` folder structure.
- **Why:** Makes tests easy to locate beside their ownership boundary.
- **Source:** GOV; doc 04 §1
- **Enforced by:** review:Does the test folder mirror lib?
- **Gate:** G6

### UIA-043 — Riverpod lint
- **Level:** MUST
- **Rule:** Mobile analysis MUST enable `riverpod_lint`.
- **Why:** Checks provider conventions during analysis.
- **Source:** GOV; ADR-021
- **Enforced by:** lint:riverpod_lint
- **Gate:** G6

## New decisions introduced by this file

- UIA-001: Keeps bootstrap separate from application UI.
- UIA-002: Keeps features discoverable and independently structured.
- UIA-003: Screens consume application state rather than repositories.
- UIA-004: Generated bindings stay behind repositories.
- UIA-005: Platform adapters are injected below presentation.
- UIA-006: State remains independent of widgets.
- UIA-007: Repositories remain independent of widgets.
- UIA-008: Dependencies point away from presentation.
- UIA-009: Repositories do not depend on screens.
- UIA-010: Avoids cross-feature coupling.
- UIA-011: Shared code cannot depend on a feature.
- UIA-012: Shared code cannot depend on app composition.
- UIA-013: Platform adapters remain reusable.
- UIA-014: Platform adapters do not depend on composition.
- UIA-015: Concentrates bridge access at the boundary.
- UIA-017: One engine owns domain behavior.
- UIA-018: Presentation consumes feature models rather than bridge types.
- UIA-019: State transitions remain observable and predictable.
- UIA-020: Keeps state and repository construction in their owning layers.
- UIA-021: State transitions can be tested without widget dependencies.
- UIA-022: Subscriptions track state during rendering.
- UIA-023: Limits unnecessary list rebuilds.
- UIA-024: Avoids retaining screen state without justification.
- UIA-025: Keeps composition and test substitution explicit.
- UIA-026: Dependencies remain explicit and replaceable.
- UIA-027: SQLite remains the source of UI state.
- UIA-028: Prevents competing UI state copies.
- UIA-029: History ordering uses the conversation sequence.
- UIA-030: Centralizes route composition.
- UIA-031: Keeps navigation and deep links consistent.
- UIA-032: Makes screen ownership explicit.
- UIA-033: Keeps navigation aligned with authentication state.
- UIA-034: Gives push navigation a stable route.
- UIA-035: Keeps navigation within the router contract.
- UIA-036: Platform behavior can be substituted at the boundary.
- UIA-037: One observer controls engine lifecycle transitions.
- UIA-038: State transitions are tested independently of FFI.
- UIA-039: Covers the screen states users encounter.
- UIA-040: Detects unintended shared visual changes.
- UIA-041: Exercises complete flows at the app boundary.
- UIA-042: Makes tests easy to locate beside their ownership boundary.
- UIA-043: Checks provider conventions during analysis.
