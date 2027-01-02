# UI Design System and Decision Rules

**Scope:** Governs the Flutter mobile UI design system, accessibility, localization, required screen and protocol states, UI performance, decision trees, and UI privacy under `apps/mobile/` (see `07_ui_structure.md`, UIA rules for layer boundaries).

## 1. Design system

### UID-001 — Material 3 theme foundation
- **Level:** MUST
- **Rule:** `apps/mobile` MUST enable Material 3 (`useMaterial3: true`) in `core/ui/theme/` and wire the theme in `app/` without legacy Material 2 overrides.
- **Why:** Keeps all components aligned on a single modern Material baseline.
- **Source:** GOV
- **Enforced by:** review:Does core/ui/theme/ configure ThemeData with useMaterial3: true?; test:theme_widget_test
- **Gate:** G6

### UID-002 — Design tokens location
- **Level:** MUST
- **Rule:** All color, spacing, typography, and corner-radius tokens MUST be defined under `apps/mobile/lib/core/ui/tokens/`.
- **Why:** Centralizes visual primitives so theme updates propagate without touching feature widgets.
- **Source:** doc 04 §1; GOV
- **Enforced by:** ci:check_dart_architecture.py; review:Are color, spacing, typography, and radius tokens defined under core/ui/tokens/?
- **Gate:** G6

### UID-003 — Light and dark themes required
- **Level:** MUST
- **Rule:** Both light and dark color token palettes and `ThemeData` configurations MUST be implemented in `core/ui/` and supported on every screen by G6.
- **Why:** Ensures readability across ambient lighting and system appearance settings at mobile MVP.
- **Source:** GOV
- **Enforced by:** test:golden_light_dark_tests; gate-review:G6
- **Gate:** G6

### UID-004 — Fixed spacing scale
- **Level:** MUST
- **Rule:** Layout spacing, padding, and gaps across `apps/mobile` MUST use only the 4, 8, 12, 16, 24, and 32 dp spacing tokens from `core/ui/tokens/`.
- **Why:** Prevents arbitrary pixel spacing drift across screens.
- **Source:** GOV
- **Enforced by:** ci:check_dart_architecture.py; review:Do all spacing values come from the 4/8/12/16/24/32 dp token scale?
- **Gate:** G6

### UID-005 — Shared Relay* components
- **Level:** MUST
- **Rule:** Reusable design-system widgets MUST reside in `apps/mobile/lib/core/ui/components/` and use the `Relay` class prefix (for example `RelayButton`, `RelayBanner`).
- **Why:** Makes shared primitives discoverable and prevents duplicate feature widgets.
- **Source:** GOV
- **Enforced by:** review:Are reusable UI components placed in core/ui/components/ and prefixed with Relay?
- **Gate:** G6

### UID-006 — No hard-coded styles outside core/ui
- **Level:** MUST NOT
- **Rule:** Dart files outside `apps/mobile/lib/core/ui/` MUST NOT contain `Color(0x...)`, `Colors.*`, raw `TextStyle(` constructors, or numeric `EdgeInsets` literals.
- **Why:** Guarantees theme consistency and dark-mode compliance across features.
- **Source:** GOV
- **Enforced by:** ci:check_dart_architecture.py; lint:custom_lint
- **Gate:** G6

## 2. Accessibility

### UID-007 — WCAG 2.2 AA contrast ratios
- **Level:** MUST
- **Rule:** Foreground and background token pairs in both light and dark themes MUST meet WCAG 2.2 AA contrast minimums of 4.5:1 for normal text and 3:1 for large text and UI components.
- **Why:** Keeps text and controls legible for users with low vision.
- **Source:** GOV
- **Enforced by:** test:contrast_token_test; gate-review:G6
- **Gate:** G6

### UID-008 — Minimum 48x48 dp tap targets
- **Level:** MUST
- **Rule:** Every interactive control MUST expose a touch target of at least 48×48 dp. The one exception is the squares of a Campfire board on narrow phones, within the limits of ADR-079.
- **Why:** Prevents missed taps on small icons and compact controls.
- **Source:** GOV
- **Enforced by:** test:a11y_widget_tests; review:Do all interactive controls meet the 48x48 dp minimum tap target?
- **Gate:** G6

### UID-009 — Semantics labels on icons and statuses
- **Level:** MUST
- **Rule:** Every icon-only button and message delivery, read, or failed status icon MUST provide a localized `Semantics` label or tooltip for screen readers.
- **Why:** Makes navigation and message delivery states usable with TalkBack and VoiceOver.
- **Source:** GOV
- **Enforced by:** test:a11y_widget_tests; review:Do icon-only buttons and message status icons expose localized Semantics labels?
- **Gate:** G6

### UID-010 — Logical focus and reading order
- **Level:** MUST
- **Rule:** Screens MUST maintain a logical keyboard and screen-reader traversal order using `FocusTraversalGroup` or explicit `Semantics` ordering whenever visual layout differs from widget tree order.
- **Why:** Ensures assistive technologies read controls and timelines in meaningful order.
- **Source:** GOV
- **Enforced by:** test:a11y_widget_tests; review:Does screen-reader traversal match the logical reading order?
- **Gate:** G6

### UID-011 — Support 200% text scale
- **Level:** MUST
- **Rule:** All screens and `Relay*` components MUST lay out without `RenderFlex` overflow or clipped primary controls at 200% text scale (`textScaler` 2.0).
- **Why:** Preserves full app usability for users who enlarge system fonts.
- **Source:** GOV
- **Enforced by:** test:text_scale_200_widget_tests
- **Gate:** G6

### UID-012 — Respect reduce-motion preferences
- **Level:** MUST
- **Rule:** UI transitions and non-essential animations MUST inspect `MediaQuery.disableAnimations` (and `accessibleNavigation`) and omit or minimize motion when enabled.
- **Why:** Avoids vestibular discomfort and respects platform accessibility settings.
- **Source:** GOV
- **Enforced by:** test:a11y_widget_tests; review:Are non-essential animations disabled or minimized when disableAnimations is true?
- **Gate:** G6

### UID-013 — Status never conveyed by color alone
- **Level:** MUST NOT
- **Rule:** Connection state, message status, and validation errors MUST NOT be conveyed by color alone, pairing every color cue with an icon, text, or semantic label.
- **Why:** Ensures color-blind users and screen-reader users receive identical status information.
- **Source:** ADR-016; GOV
- **Enforced by:** test:a11y_widget_tests; review:Is every status indicator understandable without color perception?
- **Gate:** G6

## 3. Localization and formatting

### UID-014 — Externalize all user-visible strings via ARB
- **Level:** MUST
- **Rule:** All user-visible strings MUST live in ARB files under `apps/mobile/lib/core/l10n/` via `gen-l10n`, with zero hard-coded user-visible string literals in widget code.
- **Why:** Keeps copy centralized and translation-ready without touching widgets.
- **Source:** GOV
- **Enforced by:** ci:check_dart_architecture.py; review:Are all UI strings loaded from AppLocalizations ARB files?
- **Gate:** G6

### UID-015 — Format server timestamps in device locale and timezone
- **Level:** MUST
- **Rule:** Displayed timestamps for confirmed messages and events MUST derive from authoritative server timestamps and MUST render in the device's current locale and time zone via `intl`.
- **Why:** Prevents skewed device clocks from misordering or mislabeling conversation history.
- **Source:** doc 02 §3.1; GOV
- **Enforced by:** test:timestamp_formatting_tests; review:Do confirmed messages display server timestamps formatted in device locale and timezone?
- **Gate:** G6

### UID-016 — ICU pluralization in ARB files
- **Level:** MUST
- **Rule:** Count-dependent UI copy (unread messages, active devices, retention days) MUST use ICU plural syntax inside ARB files rather than conditional string building in Dart.
- **Why:** Handles language-specific plural rules accurately across locales.
- **Source:** GOV
- **Enforced by:** review:Do all count-based strings use ICU plural rules in ARB files?
- **Gate:** G6

## 4. Required screen states and protocol UX

### UID-017 — Four canonical states on every async screen
- **Level:** MUST
- **Rule:** Every asynchronous screen MUST render distinct `loading`, `empty`, `error`, and `data` states, offering a retry action in the error state only when the error is retryable.
- **Why:** Prevents blank screens and avoids futile retries on permanent failures.
- **Source:** doc 03 §3; GOV
- **Enforced by:** test:screen_state_widget_tests; review:Does the screen implement loading, empty, error (retryable-gated), and data states?
- **Gate:** G6

### UID-018 — Connecting banner 2-second threshold
- **Level:** MUST
- **Rule:** The UI MUST show a `"Connecting…"` banner only when the engine runtime state has remained outside `Online` for more than 2 seconds.
- **Why:** Informs users of real connectivity delays without flashing banners during fast reconnects.
- **Source:** doc 03 §8; GOV
- **Enforced by:** test:connection_banner_widget_test; runtime:debounced_connection_banner
- **Gate:** G6

### UID-019 — Message delivery and read status display
- **Level:** MUST
- **Rule:** Sent message items MUST display status as a clock icon for `pending`, one check for `sent`, two checks for `delivered`, and two filled checks for `read`.
- **Why:** Aligns user-visible status cues with the server acceptance, delivery, and read-cursor model.
- **Source:** ADR-016; doc 02 §3.3; GOV
- **Enforced by:** test:message_status_widget_test
- **Gate:** G6

### UID-020 — Failed message state only on non-retryable errors
- **Level:** MUST
- **Rule:** Messages MUST enter the `failed` UI state (offering Retry and Delete actions) only on non-retryable send errors (`forbidden`, `idempotency_conflict`, `invalid_frame`), keeping retryable errors in `pending` while the engine retries.
- **Why:** Prevents alarming users with false failures while offline or during transient outages.
- **Source:** doc 03 §3; ADR-010; GOV
- **Enforced by:** test:message_status_widget_test; review:Do retryable errors remain pending while non-retryable errors surface failed with retry and delete?
- **Gate:** G6

### UID-021 — Close-code 4002 local sign-out UX
- **Level:** MUST
- **Rule:** On WebSocket close code `4002` (session revoked), the client MUST perform local sign-out, clear local session credentials, and display `"This device was signed out"`.
- **Why:** Immediately reflects remote device revocation and prevents stuck reconnect loops.
- **Source:** doc 03 §3; ADR-017; GOV
- **Enforced by:** test:close_code_ux_tests; runtime:session_revoked_handler
- **Gate:** G6

### UID-022 — Close-code 4003 blocking update-required UX
- **Level:** MUST
- **Rule:** On WebSocket close code `4003` (protocol violation or unsupported version), the client MUST halt connection retries and present a blocking `"Update required"` screen.
- **Why:** Stops incompatible clients from hammering the gateway when a protocol upgrade is mandatory.
- **Source:** doc 03 §3; GOV
- **Enforced by:** test:close_code_ux_tests; runtime:unsupported_version_handler
- **Gate:** G6

### UID-023 — Silent reconnect on transient close codes
- **Level:** MUST
- **Rule:** On WebSocket close codes `4001`, `4008`, `4009`, and `4010`, the UI MUST rely on silent engine reconnect without signing out or presenting an error modal, except that after three qualifying post-refresh failures under ADR-042 it MUST show retryable connection-failed guidance until lifecycle resume or manual retry.
- **Why:** Keeps token refreshes, backpressure resets, and rolling deploys seamless for the user.
- **Source:** doc 03 §3; ADR-042; GOV
- **Enforced by:** test:close_code_ux_tests
- **Gate:** G6

### UID-024 — Push notification tap opens target conversation
- **Level:** MUST
- **Rule:** Tapping a push notification MUST trigger engine sync and navigate via `go_router` directly to the conversation identified in the push payload.
- **Why:** Takes the user straight to the incoming conversation while keeping push purely a wake-up hint.
- **Source:** ADR-011; ADR-021; GOV
- **Enforced by:** test:push_navigation_test; review:Does tapping a push notification route to the payload conversation ID?
- **Gate:** G6

### UID-025 — Device management list and confirmed revocation
- **Level:** MUST
- **Rule:** The device management screen in `features/devices/` MUST list active devices (up to the 5-device limit) and require explicit user confirmation before revoking a device.
- **Why:** Prevents accidental session termination while exposing multi-device access control.
- **Source:** doc 01 §4; doc 03 §6; GOV
- **Enforced by:** test:device_management_widget_test; review:Does revoking a device require explicit user confirmation?
- **Gate:** G6

### UID-026 — Deletion confirmation and parked-deletion disclosure
- **Level:** MUST
- **Rule:** The account deletion flow MUST require explicit user confirmation and explain the parked-deletion policy before submitting the request (credentials, sessions, devices, and push tokens are removed; sent messages are parked behind a `"Message deleted"` placeholder with `"Deleted user"` attribution and are not auto-purged), and message deletion UX MUST explain that deleted messages are parked for everyone and can be restored by the sender.
- **Why:** Prevents accidental deletion and communicates `ADR-022` parked-deletion and restore terms clearly instead of a 30-day purge.
- **Source:** ADR-019; ADR-022; doc 01 §10; doc 01 §11; GOV
- **Enforced by:** test:account_deletion_widget_test; gate-review:G7
- **Gate:** G6

## 5. UI performance

### UID-027 — Reverse ListView.builder for chat messages
- **Level:** MUST
- **Rule:** Chat message timelines MUST use `ListView.builder` (or `SliverList.builder`) with `reverse: true` so rendering stays lazy and anchored at the newest message.
- **Why:** Keeps memory and frame build time bounded regardless of conversation length.
- **Source:** GOV
- **Enforced by:** review:Does the chat timeline use ListView.builder with reverse: true?
- **Gate:** G6

### UID-028 — Prefer const constructors in widget trees
- **Level:** SHOULD
- **Rule:** Stateless widgets, static wrappers, and leaf nodes SHOULD use `const` constructors throughout `apps/mobile/lib/`.
- **Why:** Lets Flutter short-circuit element rebuilds on unchanged subtrees.
- **Source:** GOV
- **Enforced by:** lint:prefer_const_constructors; ci:flutter_analyze
- **Gate:** G6

### UID-029 — No I/O or heavy computation in build()
- **Level:** MUST NOT
- **Rule:** `Widget.build()` methods MUST NOT perform synchronous or asynchronous I/O, bridge FFI calls, secure-storage access, or heavy data transformations.
- **Why:** Keeps frame build budgets predictable and avoids repeated work during animations or scrolling.
- **Source:** doc 02 §2; GOV
- **Enforced by:** review:Are bridge calls, storage access, and heavy work kept outside Widget.build()?
- **Gate:** G6

### UID-030 — Narrow Riverpod rebuilds with select()
- **Level:** MUST
- **Rule:** Message rows, status badges, and high-frequency UI consumers watching multi-field providers MUST use `ref.watch(provider.select(...))` to rebuild only on relevant field changes.
- **Why:** Prevents whole-list or whole-screen rebuilds on every delivery or presence event.
- **Source:** ADR-021; GOV
- **Enforced by:** review:Do list items and status widgets use provider.select() for narrow rebuilds?
- **Gate:** G6

### UID-031 — 60 fps frame budget on target test devices
- **Level:** SHOULD
- **Rule:** Conversation list scrolling, chat timeline scrolling, and screen navigation SHOULD sustain 60 fps (p95 frame time ≤ 16.6 ms) on the documented physical test devices.
- **Why:** Ensures responsive mobile interactions under realistic message volumes.
- **Source:** doc 01 §4; doc 03 §9; GOV
- **Enforced by:** test:flutter_drive_perf_profile; gate-review:G6
- **Gate:** G6

### UID-032 — Track startup time, battery, and memory
- **Level:** MUST
- **Rule:** Cold startup latency, resident memory, and battery impact MUST be benchmarked and recorded against the documented test environment before tester release.
- **Why:** Establishes a repeatable baseline to catch mobile regressions before release.
- **Source:** doc 03 §9
- **Enforced by:** test:mobile_perf_benchmarks; gate-review:G7
- **Gate:** G7

## 6. UI decision rules

### UID-033 — Persisted and server-derived state lives in engine SQLite
- **Level:** MUST
- **Rule:** Persisted or server-derived state MUST reside in Rust engine SQLite, be read by `features/<feature>/data/` repositories upon engine `"changed"` notifications, and flow to UI via Riverpod providers (see `07_ui_structure.md`, UIA rules). There are four exceptions. The chosen look is one key in the phone's key-value store, because it is needed before the engine opens (ADR-073). The state of an app update is a private Android preference file without account data, because the installing job runs without the engine (ADR-074). The IDs and times of open reminders, without their text, are a private Android file, because the alarms must be set again after a restart of the phone without the engine (ADR-077). Arena's stars, cup, figure and settings are one small private file without names, dates or account data, because Arena works without an account and apart from Relay's data (ADR-086).
- **Why:** Prevents split-brain state duplication across the FFI boundary.
- **Source:** doc 02 §2; ADR-018; ADR-021; ADR-073; ADR-074; ADR-077; ADR-086
- **Enforced by:** ci:check_dart_architecture.py; review:Is persisted state queried from SQLite via data/ repositories on engine notifications?
- **Gate:** G6

### UID-034 — Ephemeral widget-only state stays in StatefulWidget
- **Level:** MUST
- **Rule:** Ephemeral widget-local UI state (`TextEditingController`, `FocusNode`, local animation or expansion state) MUST live inside a `StatefulWidget` rather than shared Riverpod providers.
- **Why:** Avoids lifecycle leaks and unnecessary provider boilerplate for single-widget concerns.
- **Source:** ADR-021; GOV
- **Enforced by:** review:Is widget-only ephemeral state kept in StatefulWidget rather than Riverpod providers?
- **Gate:** G6

### UID-035 — Cross-widget screen state uses autoDispose providers
- **Level:** MUST
- **Rule:** Non-persisted state shared across multiple widgets on a screen (filters, multi-select state, form submission state) MUST live in `.autoDispose` Riverpod providers, with zero global mutable UI variables or singletons.
- **Why:** Ensures transient screen state cleans up automatically when leaving the route.
- **Source:** ADR-021; GOV
- **Enforced by:** lint:riverpod_lint; review:Do cross-widget screen states use autoDispose providers without global mutable state?
- **Gate:** G6

### UID-036 — Reuse or promote shared widgets to core/ui/components
- **Level:** MUST
- **Rule:** New UI needs MUST reuse existing `Relay*` widgets in `core/ui/components/` when suitable, promote any widget shared by 2 or more features into `core/ui/components/` as `Relay*`, and keep single-feature widgets in `features/<feature>/presentation/widgets/`.
- **Why:** Prevents cross-feature imports and duplicated UI code.
- **Source:** doc 04 §1; GOV
- **Enforced by:** ci:check_dart_architecture.py; review:Are widgets shared by >=2 features promoted to core/ui/components/Relay*?
- **Gate:** G6

### UID-037 — New pub package justification
- **Level:** MUST
- **Rule:** Adding any package to `apps/mobile/pubspec.yaml` beyond `flutter_riverpod`, `riverpod_annotation`, `riverpod_generator`, `riverpod_lint`, `build_runner`, `go_router`, `flutter_secure_storage`, and `intl` MUST include a PR justification covering license, maintenance activity, Android/iOS support, and binary size impact (see `13_workflow.md`, WF rules).
- **Why:** Controls supply-chain risk, binary bloat, and platform breakage on mobile.
- **Source:** GOV
- **Enforced by:** review:Does the PR justify license, maintenance, platform support, and size for every added pub package?
- **Gate:** G6

### UID-038 — Forbidden duplicate stack packages
- **Level:** MUST NOT
- **Rule:** `apps/mobile/pubspec.yaml` MUST NOT add a second state-management library, a second routing library, or any Dart HTTP or WebSocket client package. The download of an app update is handed to Android's `DownloadManager` by the Kotlin part (ADR-074); it adds no package.
- **Why:** Preserves ADR-021 uniformity and keeps all network transport inside the Rust client engine.
- **Source:** ADR-001; ADR-021; ADR-074; GOV
- **Enforced by:** ci:check_dart_architecture.py; review:Does pubspec.yaml avoid extra state, routing, or Dart HTTP/WS client packages?
- **Gate:** G6

### UID-039 — New screen completeness checklist
- **Level:** MUST
- **Rule:** Every new screen MUST register a route constant in `app/router/`, place one route-level widget in `features/<feature>/presentation/screens/`, implement the 4 canonical states (when async), source copy from ARB l10n, add semantics labels, and include a widget test.
- **Why:** Guarantees consistent architecture, accessibility, localization, and test coverage on every route.
- **Source:** ADR-021; GOV
- **Enforced by:** ci:check_dart_architecture.py; test:screen_widget_tests; review:Does the new screen include route, 4 states, ARB l10n, semantics labels, and widget test?
- **Gate:** G6

### UID-040 — Design deviations go through core/ui with goldens
- **Level:** MUST
- **Rule:** Any visual design deviation (new colors, spacing, typography, or component variants) MUST be implemented as a token or `Relay*` component update in `core/ui/` with updated golden tests, rather than overridden locally in `features/`.
- **Why:** Keeps the design system coherent and prevents one-off visual drift.
- **Source:** GOV
- **Enforced by:** ci:check_dart_architecture.py; test:golden_tests; review:Are design deviations implemented in core/ui/ with updated goldens?
- **Gate:** G6

### UID-041 — Map engine error codes via core/errors
- **Level:** MUST
- **Rule:** User-facing errors MUST be mapped from typed Rust bridge error codes to localized messages in `apps/mobile/lib/core/errors/`, never displaying raw engine error strings or stack traces.
- **Why:** Ensures clear, localized recovery guidance without leaking internal Rust diagnostics.
- **Source:** ADR-018; doc 03 §3; GOV
- **Enforced by:** test:error_mapping_tests; review:Are all UI errors mapped via core/errors/ to localized messages?
- **Gate:** G6

## 7. Privacy and security in UI

### UID-042 — No message content in push notifications
- **Level:** MUST NOT
- **Rule:** Push notifications in MVP MUST NOT include or render message body text or sender message previews; visible alerts show only a generic `"New message"` notice and the conversation identifier.
- **Why:** Protects message privacy on lock screens and keeps APNs/FCM payloads E2EE-ready.
- **Source:** ADR-011; ADR-013; doc 03 §6
- **Enforced by:** test:push_payload_tests; review:Do MVP notifications omit message text and previews?
- **Gate:** G6

### UID-043 — No message content or secrets in analytics, crashes, or logs
- **Level:** MUST NOT
- **Rule:** Client analytics events, crash reports, and diagnostic logs MUST NOT contain message bodies, conversation content, access/refresh tokens, push tokens, or encryption keys (`SEC-001`).
- **Why:** Prevents sensitive user data and credentials from leaking into telemetry pipelines.
- **Source:** doc 03 §6; doc 02 §7
- **Enforced by:** test:client_redaction_tests; gate-review:G7
- **Gate:** G6

### UID-044 — Sensitive tokens and keys stay out of UI state
- **Level:** MUST NOT
- **Rule:** Refresh tokens, SQLCipher database keys, and access tokens MUST NOT be stored in Dart UI state, plain preferences, or logs; refresh tokens and DB keys remain in `flutter_secure_storage` while access tokens remain in Rust engine memory.
- **Why:** Protects session credentials and local encryption keys from extraction or unintended exposure.
- **Source:** ADR-010; ADR-017; doc 03 §8
- **Enforced by:** review:Are refresh tokens and DB keys isolated to flutter_secure_storage and access tokens kept in Rust memory?
- **Gate:** G6

## New decisions introduced by this file
- `UID-001`: Adopts Material 3 (`useMaterial3: true`) as the unified Flutter theme baseline.
- `UID-002`: Standardizes design token modules (`color`, `spacing`, `typography`, `radius`) under `core/ui/tokens/`.
- `UID-003`: Requires both light and dark themes to ship at G6 rather than deferring dark mode.
- `UID-004`: Locks UI spacing to the 4/8/12/16/24/32 dp scale.
- `UID-005`: Requires shared design-system widgets in `core/ui/components/` to use the `Relay*` naming prefix.
- `UID-006`: Bans raw colors, `TextStyle(`, and numeric `EdgeInsets` literals outside `core/ui/`.
- `UID-007`: Sets WCAG 2.2 AA contrast minimums (4.5:1 text, 3:1 large text/UI) as the release baseline.
- `UID-008`: Sets 48×48 dp as the minimum touch target for interactive controls.
- `UID-009`: Requires localized `Semantics` labels on icon-only buttons and message status icons.
- `UID-010`: Requires explicit logical focus and screen-reader traversal ordering where layout differs from tree order.
- `UID-011`: Requires all screens and components to survive 200% text scaling without overflow or clipping.
- `UID-012`: Requires animations to honor `MediaQuery.disableAnimations` and `accessibleNavigation`.
- `UID-013`: Prohibits conveying connection, message, or validation status by color alone.
- `UID-014`: Mandates ARB files under `core/l10n/` via `gen-l10n` with zero user-visible string literals in widgets.
- `UID-015`: Standardizes display of server timestamps in the device's local locale and time zone via `intl`.
- `UID-016`: Requires ICU pluralization in ARB files for all count-based copy.
- `UID-017`: Requires every async screen to implement `loading`, `empty`, `error` (retry only if retryable), and `data` states.
- `UID-018`: Sets the > 2 s threshold before showing the `"Connecting…"` banner.
- `UID-019`: Defines the exact icons for `pending`, `sent`, `delivered`, and `read` message states.
- `UID-020`: Restricts the `failed` message UI state (with Retry/Delete) to non-retryable send errors.
- `UID-021`: Defines the `"This device was signed out"` local sign-out UX for close code `4002`.
- `UID-022`: Defines the blocking `"Update required"` screen UX for close code `4003`.
- `UID-023`: Defines silent reconnect UX for transient close codes, with retryable guidance after the ADR-042 failure threshold.
- `UID-024`: Requires push notification taps to trigger sync and navigate directly to the target conversation.
- `UID-025`: Requires an explicit confirmation step before revoking a device in `features/devices/`.
- `UID-026`: Requires explicit confirmation and parked-deletion/restore policy disclosure in deletion flows.
- `UID-027`: Mandates `ListView.builder` (`reverse: true`) for chat message timelines.
- `UID-028`: Recommends `const` constructors across widget trees for rebuild efficiency.
- `UID-029`: Prohibits I/O, bridge calls, secure-storage access, and heavy work inside `Widget.build()`.
- `UID-030`: Mandates `ref.watch(provider.select(...))` for narrow rebuilds on lists and high-frequency state.
- `UID-031`: Establishes a 60 fps frame target (p95 ≤ 16.6 ms) on documented test devices at G6.
- `UID-034`: Assigns widget-local ephemeral state strictly to `StatefulWidget`.
- `UID-035`: Assigns cross-widget screen state to `.autoDispose` providers and bans global mutable UI state.
- `UID-036`: Codifies widget reuse and the ≥ 2-feature promotion threshold into `core/ui/components/Relay*`.
- `UID-037`: Requires PR justification (license, maintenance, Android/iOS support, size) for any pub dependency beyond the baseline list.
- `UID-038`: Bans duplicate state-management or routing packages and all Dart HTTP/WebSocket clients.
- `UID-039`: Defines the mandatory 6-part completeness checklist for every new screen.
- `UID-040`: Requires design deviations to update `core/ui/` and golden tests rather than using local feature overrides.
- `UID-041`: Requires all user-facing errors to map from bridge error codes through `core/errors/` with no raw engine strings shown.
