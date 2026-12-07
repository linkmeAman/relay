# ADR-021: Flutter State Management and Routing

- **Status:** Accepted
- **Date:** 2026-12-07
- **Deciders:** project owner

## Context

`ADR-001` (`doc 02 §4`) chooses Flutter for the mobile UI (`apps/mobile`) behind a narrow `flutter_rust_bridge` FFI boundary. Under the `doc 02 §2` state rule, Rust-owned SQLite is the client source of UI state: the engine writes SQLite and emits bounded `"changed"` notifications over the bridge, and Dart re-queries without duplicating authoritative state. `doc 04 §1` structures `apps/mobile/lib/features/<feature>/` into `data/`, `application/`, and `presentation/`, requiring explicit DI, widget-free state tests, and deep linking (including push taps per `ADR-011`).

## Decision

Adopt **Riverpod** (`flutter_riverpod` and `riverpod_annotation`; dev packages `riverpod_generator`, `riverpod_lint`, `build_runner`) for state management and dependency injection, and **`go_router`** for navigation and deep linking across `apps/mobile`:

- `features/<feature>/data/` wraps the bridge, re-queries SQLite on engine `"changed"` streams, and exposes repository providers returning immutable feature models.
- `features/<feature>/application/` declares providers and notifiers (`autoDispose` by default for screen state) with no widget imports.
- `features/<feature>/presentation/` consumes providers via `ref.watch` / `select()` and navigates by named routes.
- `app/router/` defines the single `go_router` instance with constant route names/paths, a session-state auth redirect guard, and deep-link routes (e.g., `/conversations/:conversationId`).

## Consequences

- **Positive:** Stream/async providers (`AsyncValue`) match SQLite re-query notifications cleanly; compile-time provider graphs and `ProviderScope` overrides replace global singletons; `go_router` centralizes auth redirects and push deep links.
- **Negative:** Adds Dart codegen (`build_runner`) to CI alongside `flutter_rust_bridge` codegen; enforces `riverpod_lint`; forbids adding any second state-management, routing, or Dart HTTP/WebSocket library in `apps/mobile/pubspec.yaml`.

## Alternatives considered

- **Bloc / Cubit:** Explicit event/state transitions, but adds higher boilerplate for query-and-rebuild flows and lacks built-in compile-time DI across repositories and services.
- **`Provider` + `ChangeNotifier`:** Simpler baseline, but has weaker compile-time safety, manual disposal, and less ergonomic async/stream composition.
- **`get_it` service locator:** Rejected because global mutable lookup hides dependencies and weakens scoped overrides in widget and provider tests.

## Revisit when

- A Riverpod major version breaks the provider/codegen pattern used in `apps/mobile`, or
- A native mobile UI is adopted and Flutter is replaced (`ADR-001` revisit trigger).

## Related rules

- `docs/governance/07_ui_structure.md` (`UIA`)
- `docs/governance/08_ui_design_and_decisions.md` (`UID`)
- `docs/governance/01_decision_governance.md` (`DEC-001`, `DEC`)
